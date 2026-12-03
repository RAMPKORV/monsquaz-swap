//! The Discord lease of the single-writer guard.
//!
//! Two computers that share no backup folder still share the Discord channel.
//! The bot keeps one lease message in the host-alert channel. The message
//! holds a lease id (random for each claim), the fencing epoch, and the last
//! heartbeat as a Discord timestamp. It names no person, no host, and no
//! machine id. The database keeps the lease id of the current claim, so the
//! same computer knows its own message.
//! Discord has no compare-and-swap, so two exact simultaneous starts can both
//! write; the next heartbeat sees the other machine at the same epoch and
//! stops one of them.

use swap_db::writer::{self, WriterError, WriterLock};
use swap_discord::{DiscordChannelId, DiscordError, DiscordPort, MessageId, OutboundMessage};
use thiserror::Error;

/// shortcut: scan only the newest 500 channel messages for the lease, upgrade to a pinned lease when the alert channel gets more traffic.
pub const LEASE_SCAN_LIMIT: usize = 500;
const DATA_PREFIX: &str = "-# swap-lease ";

#[derive(Debug, Error)]
pub enum LeaseError {
    #[error("the bot lock in Discord is not available: {0}")]
    Discord(#[from] DiscordError),
    #[error(transparent)]
    Writer(#[from] WriterError),
}

/// One lease message as the app read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub message_id: MessageId,
    pub lock: WriterLock,
}

/// The result of one lease heartbeat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Renewal {
    /// The lease names this machine at its epoch, with the new heartbeat.
    Held(WriterLock),
    /// Another machine or a newer epoch holds the lease. Stop the bot.
    Lost(WriterLock),
}

/// The lease text for the lease id `token` at `epoch`.
pub fn render(token: &str, epoch: u64, now: i64) -> OutboundMessage {
    OutboundMessage::text(format!(
        "Monsquaz Swap bot status, last check <t:{now}:R>. Do not delete.\n{DATA_PREFIX}{token} {epoch}"
    ))
}

/// Read a lease message. A lease with one of the `own` lease ids reads back
/// as `me`; any other lease id reads as another machine.
pub fn parse(content: &str, me: &str, own: &[&str]) -> Option<WriterLock> {
    let data = content
        .lines()
        .find_map(|line| line.strip_prefix(DATA_PREFIX))?;
    let mut fields = data.split_whitespace();
    let id = fields.next()?;
    let epoch = fields.next()?.parse().ok()?;
    let heartbeat_at = content
        .split("<t:")
        .nth(1)?
        .split(':')
        .next()?
        .parse()
        .ok()?;
    let machine_id = if own.contains(&id) {
        me.to_string()
    } else {
        id.to_string()
    };
    Some(WriterLock {
        machine_id,
        heartbeat_at,
        epoch,
    })
}

/// The lease with the highest epoch, then the newest heartbeat.
pub async fn read(
    discord: &dyn DiscordPort,
    channel: &DiscordChannelId,
    me: &str,
    own: &[&str],
) -> Result<Option<Lease>, DiscordError> {
    Ok(discord
        .fetch_own_channel_messages(channel, LEASE_SCAN_LIMIT)
        .await?
        .into_iter()
        .filter_map(|message| {
            parse(&message.content, me, own).map(|lock| Lease {
                message_id: message.message_id,
                lock,
            })
        })
        .max_by_key(|lease| (lease.lock.epoch, lease.lock.heartbeat_at)))
}

/// Edit the lease message in place, or send one when the channel has none.
pub async fn write(
    discord: &dyn DiscordPort,
    channel: &DiscordChannelId,
    existing: Option<&Lease>,
    me: &str,
    token: &str,
    epoch: u64,
    now: i64,
) -> Result<WriterLock, DiscordError> {
    let message = render(token, epoch, now);
    match existing {
        Some(lease) => {
            discord
                .edit_channel_message(channel, &lease.message_id, message)
                .await?
        }
        None => {
            discord.send_channel_message(channel, message).await?;
        }
    }
    Ok(WriterLock {
        machine_id: me.to_string(),
        heartbeat_at: now,
        epoch,
    })
}

/// Claim or take over the writer role. `local` gets the lease that Discord
/// shows, records it, and returns the new epoch from the local copies (it
/// refuses a fresh foreign lease on a normal start). Then the lease shows the
/// new epoch and the new lease id `next`; `local` also keeps `next` for the
/// claim. `previous` is the lease id of the last claim of this machine.
/// Returns the new epoch and the lease as written.
pub async fn acquire<F>(
    discord: &dyn DiscordPort,
    channel: &DiscordChannelId,
    me: &str,
    (previous, next): (Option<&str>, &str),
    now: i64,
    local: F,
) -> Result<(u64, WriterLock), LeaseError>
where
    F: FnOnce(Option<&WriterLock>) -> Result<u64, WriterError>,
{
    let own: Vec<&str> = previous.into_iter().chain([next]).collect();
    let lease = read(discord, channel, me, &own).await?;
    let epoch = local(lease.as_ref().map(|lease| &lease.lock))?;
    let written = write(discord, channel, lease.as_ref(), me, next, epoch, now).await?;
    Ok((epoch, written))
}

/// One lease heartbeat at `epoch` with the lease id `token` of the claim. A
/// missing lease is written again.
pub async fn renew(
    discord: &dyn DiscordPort,
    channel: &DiscordChannelId,
    me: &str,
    token: &str,
    epoch: u64,
    now: i64,
) -> Result<Renewal, DiscordError> {
    let lease = read(discord, channel, me, &[token]).await?;
    if let Some(lease) = &lease
        && !writer::holds(std::slice::from_ref(&Some(lease.lock.clone())), me, epoch)
    {
        return Ok(Renewal::Lost(lease.lock.clone()));
    }
    Ok(Renewal::Held(
        write(discord, channel, lease.as_ref(), me, token, epoch, now).await?,
    ))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use swap_core::EventState;
    use swap_db::writer::{STALE_AFTER_SECS, TAKEOVER_CONFIRMATION, WriterFence};
    use swap_db::{Db, DeliveryRepo, EventRecord, EventRepo};
    use swap_discord::FakeDiscord;
    use swap_files::BlobStore;

    use super::*;
    use crate::delivery::{DeliveryWorker, PendingDelivery, enqueue_pending};

    const ME: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const NOW: i64 = 1_800_000_000;

    fn channel() -> DiscordChannelId {
        DiscordChannelId::new("alerts")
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

    const FOREIGN: &str = "0123456789abcdef";

    /// A normal start or a takeover with the lease ids from the database.
    async fn take(
        discord: &FakeDiscord,
        db: &Db,
        root: Option<&std::path::Path>,
        me: &'static str,
        now: i64,
        takeover: bool,
    ) -> Result<(u64, WriterLock), LeaseError> {
        let previous = writer::read_lease_token(db.conn(), me).unwrap();
        let next = writer::new_lease_token().unwrap();
        acquire(
            discord,
            &channel(),
            me,
            (previous.as_deref(), &next),
            now,
            |lease| {
                writer::record_discord_lease(db.conn(), lease)?;
                let epoch = if takeover {
                    writer::take_over(db.conn(), root, me, now, TAKEOVER_CONFIRMATION)?
                } else {
                    writer::claim(db.conn(), root, me, now)?
                };
                writer::store_lease_token(db.conn(), me, &next)?;
                Ok(epoch)
            },
        )
        .await
    }

    async fn heartbeat(discord: &FakeDiscord, db: &Db, me: &str, epoch: u64, now: i64) -> Renewal {
        let token = writer::read_lease_token(db.conn(), me).unwrap().unwrap();
        renew(discord, &channel(), me, &token, epoch, now)
            .await
            .unwrap()
    }

    async fn post_lease(discord: &FakeDiscord, token: &str, epoch: u64, at: i64) {
        discord
            .send_channel_message(&channel(), render(token, epoch, at))
            .await
            .unwrap();
    }

    async fn lease_texts(discord: &FakeDiscord) -> Vec<String> {
        discord
            .fetch_own_channel_messages(&channel(), 50)
            .await
            .unwrap()
            .into_iter()
            .map(|message| message.content)
            .collect()
    }

    fn lease_token(content: &str) -> String {
        content
            .lines()
            .find_map(|line| line.strip_prefix(DATA_PREFIX))
            .and_then(|data| data.split_whitespace().next())
            .unwrap()
            .to_string()
    }

    // scenario: A recent bot lock in Discord blocks the bot without a shared backup folder
    #[tokio::test]
    async fn a_fresh_foreign_discord_lease_blocks_start() {
        let discord = FakeDiscord::new();
        post_lease(&discord, FOREIGN, 3, NOW - STALE_AFTER_SECS + 1).await;
        let db = database();
        let result = take(&discord, &db, None, ME, NOW, false).await;
        assert!(matches!(
            result,
            Err(LeaseError::Writer(WriterError::Foreign(_)))
        ));
        assert_eq!(writer::read_db_lock(db.conn()).unwrap(), None);
        let texts = lease_texts(&discord).await;
        assert_eq!(texts.len(), 1);
        assert_eq!(
            parse(&texts[0], ME, &[]).unwrap().epoch,
            3,
            "the lease stays"
        );
        assert!(discord.sent_dms().is_empty(), "no message to participants");
        assert!(discord.sent_files().is_empty());
    }

    // scenario: A stale bot lock does not block the bot
    #[tokio::test]
    async fn a_stale_discord_lease_is_taken_with_a_higher_epoch() {
        let discord = FakeDiscord::new();
        post_lease(&discord, FOREIGN, 3, NOW - STALE_AFTER_SECS).await;
        let db = database();
        let (epoch, _) = take(&discord, &db, None, ME, NOW, false).await.unwrap();
        assert_eq!(epoch, 4);
        let texts = lease_texts(&discord).await;
        assert_eq!(texts.len(), 1, "the app edits the one lease message");
        let token = writer::read_lease_token(db.conn(), ME).unwrap().unwrap();
        assert_eq!(
            parse(&texts[0], ME, &[&token]).unwrap(),
            WriterLock {
                machine_id: ME.to_string(),
                heartbeat_at: NOW,
                epoch: 4,
            }
        );
        // The next heartbeat renews the same message with the same lease id.
        assert!(matches!(
            heartbeat(&discord, &db, ME, 4, NOW + 60).await,
            Renewal::Held(_)
        ));
        let texts = lease_texts(&discord).await;
        assert_eq!(lease_token(&texts[0]), token);
        assert_eq!(
            parse(&texts[0], ME, &[&token]).unwrap().heartbeat_at,
            NOW + 60
        );
    }

    // scenario: A takeover stops the old computer before its next send
    #[tokio::test]
    async fn takeover_bumps_the_epoch_and_the_old_writer_stops_before_the_next_send() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_path_buf();
        let blobs = tempfile::tempdir().unwrap();
        let discord = FakeDiscord::new();

        // Computer A claims the writer role and runs the delivery worker.
        let db_a = database();
        let (epoch_a, _) = take(&discord, &db_a, Some(&root), ME, NOW, false)
            .await
            .unwrap();
        let db_a = db_a.with_writer_fence(WriterFence::new(ME, Some(root.clone()), epoch_a));
        let dm = PendingDelivery::Dm {
            user_id: "u1".to_string(),
            content: "hello".to_string(),
            file_ask: false,
        };
        enqueue_pending(db_a.conn(), "evt-1", &dm, NOW).unwrap();
        let db_a = Arc::new(Mutex::new(db_a));
        let worker = DeliveryWorker::new(db_a.clone(), BlobStore::new(blobs.path().join("a")));
        assert_eq!(worker.drain(&discord, NOW, 10).await.unwrap().sent, 1);

        // Computer B takes over through the shared folder and Discord.
        let db_b = database();
        let (epoch_b, _) = take(&discord, &db_b, Some(&root), OTHER, NOW + 1, true)
            .await
            .unwrap();
        assert_eq!(epoch_b, epoch_a + 1);

        // A has not run its heartbeat yet, but its next send is fenced. The
        // message differs from the first, so it is a new outbox row.
        enqueue_pending(
            db_a.lock().unwrap().conn(),
            "evt-1",
            &PendingDelivery::Dm {
                user_id: "u1".to_string(),
                content: "hello again".to_string(),
                file_ask: false,
            },
            NOW + 2,
        )
        .unwrap();
        let report = worker.drain(&discord, NOW + 2, 10).await.unwrap();
        assert_eq!(report.sent, 0);
        assert_eq!(discord.sent_dms().len(), 1);
        assert_eq!(
            DeliveryRepo::count_pending(db_a.lock().unwrap().conn()).unwrap(),
            1
        );
        // The Discord lease heartbeat of A reports the loss.
        let token_a = writer::read_lease_token(db_a.lock().unwrap().conn(), ME)
            .unwrap()
            .unwrap();
        assert!(matches!(
            renew(&discord, &channel(), ME, &token_a, epoch_a, NOW + 60).await.unwrap(),
            Renewal::Lost(WriterLock { epoch, .. }) if epoch == epoch_b
        ));
    }

    // scenario: A takeover in Discord stops the old computer at its next bot lock check
    #[tokio::test]
    async fn a_lost_discord_lease_fences_a_writer_without_a_shared_folder() {
        let discord = FakeDiscord::new();
        let db_a = database();
        let (epoch_a, _) = take(&discord, &db_a, None, ME, NOW, false).await.unwrap();
        let db_b = database();
        take(&discord, &db_b, None, OTHER, NOW + 1, true)
            .await
            .unwrap();
        let fence = WriterFence::new(ME, None, epoch_a);
        assert!(
            fence.still_writer(db_a.conn()),
            "the old computer can send until its next check"
        );
        let Renewal::Lost(lease) = heartbeat(&discord, &db_a, ME, epoch_a, NOW + 60).await else {
            panic!("A must lose the lease");
        };
        writer::record_discord_lease(db_a.conn(), Some(&lease)).unwrap();
        assert!(!fence.still_writer(db_a.conn()));
    }

    // scenario: The bot lock message names no person and no computer
    #[test]
    fn the_lease_message_names_no_person_or_host() {
        let token = writer::new_lease_token().unwrap();
        let content = render(&token, 12, NOW).content;
        assert!(!content.contains(ME), "{content}");
        assert!(!content.contains(&ME[..8]), "{content}");
        for name in ["USER", "USERNAME", "LOGNAME", "HOSTNAME", "COMPUTERNAME"] {
            if let Ok(value) = std::env::var(name)
                && value.len() > 2
            {
                assert!(!content.contains(&value), "{content} holds {name}");
            }
        }
        if let Ok(host) = std::fs::read_to_string("/etc/hostname") {
            let host = host.trim();
            if host.len() > 2 {
                assert!(!content.contains(host), "{content} holds the host name");
            }
        }
        // Only the fixed words, a Discord timestamp, the random id, and the epoch.
        let data = content.lines().nth(1).unwrap();
        assert_eq!(data, format!("{DATA_PREFIX}{token} 12"));
        assert!(content.contains(&format!("<t:{NOW}:R>")));
        assert_eq!(parse(&content, ME, &[&token]).unwrap().machine_id, ME);
        assert_eq!(parse(&content, ME, &[]).unwrap().machine_id, token);
    }

    // scenario: The bot lock message names no person and no computer
    #[tokio::test]
    async fn each_claim_shows_a_new_random_lease_id_and_knows_its_own_message() {
        let discord = FakeDiscord::new();
        let db = database();
        take(&discord, &db, None, ME, NOW, false).await.unwrap();
        let first = lease_token(&lease_texts(&discord).await[0]);
        // A restart within the stale window knows its own fresh message.
        take(&discord, &db, None, ME, NOW + 1, false).await.unwrap();
        let texts = lease_texts(&discord).await;
        assert_eq!(texts.len(), 1);
        let second = lease_token(&texts[0]);
        assert_ne!(first, second, "each claim writes a new random id");
        for token in [&first, &second] {
            assert_eq!(token.len(), 16);
            assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));
            assert!(!ME.contains(token.as_str()));
        }
    }

    #[test]
    fn a_message_without_lease_data_is_not_a_lease() {
        assert_eq!(parse("Round 1 is open <t:1:R>", ME, &[]), None);
        assert_eq!(parse("-# swap-lease abc", ME, &[]), None);
    }
}
