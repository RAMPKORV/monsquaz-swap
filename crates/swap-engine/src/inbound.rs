//! Inbound Discord handler for the classic delivery loop.
//!
//! The handler downloads attachments immediately and submits them through the
//! engine. It wakes the outbox dispatcher after each event. It never stores or
//! forwards the Discord CDN URL.

use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::{Notify, mpsc, watch};

use async_trait::async_trait;
use swap_core::RoundStatus;
use swap_db::{
    AssignmentRepo, AuditRepo, Db, DeadlineRepo, DeliveryRepo, DmCursorRepo, EventRepo,
    FallbackThreadRepo, HostDecisionRepo, MetaRepo, ParticipantRepo, ProcessedAttachmentRepo,
    RoundRepo, SeedRefusalRecord, SeedRefusalRepo, TrackRepo,
};
use swap_discord::{
    Action, AttachmentError, AttachmentFetcher, Button, ButtonStyle, CustomId, DiscordChannelId,
    DiscordError, DiscordPort, DiscordUserId, DmAttachment, InboundEvent, InboundHandler,
    InteractionRef, InteractionReply, MessageId, OutboundMessage,
};
use swap_files::BlobStore;

use crate::clock::Clock;
use crate::delivery::{
    DeliveryReport, DeliveryWorker, OFFER_EXPLANATION, PendingDelivery, enqueue_pending,
};
use crate::engine::{
    EngineError, JoinRequest, SubmissionSource, SubmitRequest, claim, event_pack,
    join_with_seed_from, pack_caption, participant_schedule, set_participant_ready, signup,
    submit_attachment,
};
use crate::leave::{
    LEAVE_WARNING, LeaveActor, RestoreAnswer, answer_restore, leave_confirm_expired,
    leave_confirm_token, leave_event,
};
use crate::preferences::{
    LIMIT_FIELD, MAX_TRACKS, TITLE_FIELD, change_limit_button, extend_ask_buttons,
    limit_confirmation, limit_modal, limit_picker, maximum_tracks, minimum_tracks, owned,
    parse_extend_ask_token, parse_extend_token, parse_limit, picks_tracks, set_participant_tracks,
    split_owner, status_buttons, title_buttons, title_modal,
};
use crate::prepare::DeliveryPreparer;
use crate::queues::QueueRegistry;
use crate::settings::EventSettings;

type InboundQueue = (
    mpsc::UnboundedSender<InboundEvent>,
    tokio::task::JoinHandle<()>,
);

#[derive(Clone)]
pub struct InboundService {
    db: Arc<Mutex<Db>>,
    store: BlobStore,
    preparer: Arc<dyn DeliveryPreparer>,
    discord: Arc<dyn DiscordPort>,
    fetcher: Arc<dyn AttachmentFetcher>,
    clock: Arc<dyn Clock>,
    worker: DeliveryWorker,
    wake: Arc<Notify>,
    queues: QueueRegistry<String, InboundQueue>,
    queue_stop: watch::Sender<bool>,
    backfill_pending: Arc<Mutex<HashSet<String>>>,
    backfill_notify: Arc<Notify>,
    backfill_warned: Arc<AtomicBool>,
    gateway_down: Arc<AtomicBool>,
    fallback_channel: Option<DiscordChannelId>,
    /// The mapped alert channel. A host card press must come from the private
    /// thread under it (MSW-281).
    alert_channel: Option<String>,
    startup_done: Arc<AtomicBool>,
    /// People with a link download in flight. A link runs outside the
    /// per-person queue, so a slow server never holds a button press (S1).
    links_in_flight: Arc<Mutex<HashSet<String>>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BackfillReport {
    pub handled: usize,
    pub failed: usize,
}

impl BackfillReport {
    pub fn complete(&self) -> bool {
        self.failed == 0
    }
}

impl InboundService {
    pub fn new(
        db: Arc<Mutex<Db>>,
        store: BlobStore,
        preparer: Arc<dyn DeliveryPreparer>,
        discord: Arc<dyn DiscordPort>,
        fetcher: Arc<dyn AttachmentFetcher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let worker = DeliveryWorker::new(db.clone(), store.clone());
        Self {
            db,
            store,
            preparer,
            discord,
            fetcher,
            clock,
            worker,
            wake: Arc::new(Notify::new()),
            queues: QueueRegistry::new(),
            queue_stop: watch::channel(false).0,
            backfill_pending: Arc::new(Mutex::new(HashSet::new())),
            backfill_notify: Arc::new(Notify::new()),
            backfill_warned: Arc::new(AtomicBool::new(false)),
            gateway_down: Arc::new(AtomicBool::new(false)),
            fallback_channel: None,
            alert_channel: None,
            startup_done: Arc::new(AtomicBool::new(false)),
            links_in_flight: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    /// Gate live events for every participant with a saved DM cursor until the
    /// startup backfill for that participant succeeds.
    pub fn mark_backfill_pending(&self) {
        let cursors = {
            let db = self.lock();
            DmCursorRepo::list(db.conn())
        };
        match cursors {
            Ok(cursors) => {
                let mut pending = self
                    .backfill_pending
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                for cursor in cursors {
                    pending.insert(cursor.user_id);
                }
            }
            Err(error) => eprintln!("DM backfill cursor list failed: {error}"),
        }
        // A person whose join DM was closed has a thread and no cursor.
        let threads = {
            let db = self.lock();
            FallbackThreadRepo::list_open(db.conn())
        };
        match threads {
            Ok(threads) => self
                .backfill_pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .extend(threads.into_iter().map(|row| row.user_id)),
            Err(error) => eprintln!("fallback thread list failed: {error}"),
        }
        // D-090: during a restore check every participant of a restored
        // event waits, also one without a DM cursor in the backup.
        let restored = {
            let db = self.lock();
            restored_participants(db.conn())
        };
        match restored {
            Ok(users) => self
                .backfill_pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .extend(users),
            Err(error) => eprintln!("restore check participant list failed: {error}"),
        }
    }

    /// After the restore check, release the people that no DM backfill
    /// finishes: those without a DM cursor, unless the check still holds them.
    fn release_people_without_cursor(&self) {
        let cursors = {
            let db = self.lock();
            DmCursorRepo::list(db.conn())
        };
        let Ok(cursors) = cursors else {
            return;
        };
        let pending = {
            let db = self.lock();
            swap_db::restore_recovery::pending(db.conn())
        };
        let Ok(pending) = pending else {
            return;
        };
        let threads = {
            let db = self.lock();
            FallbackThreadRepo::list_open(db.conn())
        };
        let mut with_cursor: HashSet<String> =
            cursors.into_iter().map(|cursor| cursor.user_id).collect();
        if let Ok(threads) = threads {
            with_cursor.extend(threads.into_iter().map(|row| row.user_id));
        }
        let waiting: Vec<String> = self
            .backfill_pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .filter(|user| !with_cursor.contains(*user))
            .filter(|user| pending.as_ref().is_none_or(|pending| !pending.holds(user)))
            .cloned()
            .collect();
        for user in waiting {
            self.finish_backfill_user(&user);
        }
    }

    fn finish_backfill_user(&self, user_id: &str) {
        let removed = self
            .backfill_pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(user_id);
        if removed {
            self.backfill_notify.notify_waiters();
        }
    }

    async fn wait_for_backfill(&self, user_id: &str) -> bool {
        let mut stop = self.queue_stop.subscribe();
        loop {
            if *stop.borrow() {
                return false;
            }
            let pending = self
                .backfill_pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .contains(user_id);
            if !pending {
                return true;
            }
            let notified = self.backfill_notify.notified();
            let still_pending = self
                .backfill_pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .contains(user_id);
            if !still_pending {
                return true;
            }
            tokio::select! {
                changed = stop.changed() => {
                    if changed.is_err() || *stop.borrow() {
                        return false;
                    }
                }
                _ = notified => {}
            }
        }
    }

    fn queue_sender(&self, user_id: &str) -> Result<mpsc::UnboundedSender<InboundEvent>, String> {
        self.queues
            .with_entry(
                user_id.to_string(),
                || {
                    let (sender, mut receiver) = mpsc::unbounded_channel();
                    let service = self.clone();
                    let mut stop = self.queue_stop.subscribe();
                    let task = tokio::spawn(async move {
                        loop {
                            if *stop.borrow() {
                                break;
                            }
                            tokio::select! {
                                changed = stop.changed() => {
                                    if changed.is_err() || *stop.borrow() {
                                        break;
                                    }
                                }
                                event = receiver.recv() => {
                                    let Some(event) = event else {
                                        break;
                                    };
                                    if let Err(error) = service.process(event).await {
                                        eprintln!("inbound event failed: {error}");
                                    }
                                }
                            }
                        }
                    });
                    (sender, task)
                },
                |(sender, _)| sender.clone(),
            )
            .ok_or_else(|| "the inbound service is stopped".to_string())
    }

    /// Stop every per-participant queue. In-flight work finishes; queued work is
    /// dropped. The service refuses new events after this call.
    pub async fn stop_queues(&self) {
        let _ = self.queue_stop.send(true);
        let tasks = self
            .queues
            .stop()
            .into_iter()
            .map(|(_, task)| task)
            .collect::<Vec<_>>();
        for task in tasks {
            let _ = task.await;
        }
    }

    pub fn wake_notifier(&self) -> Arc<Notify> {
        self.wake.clone()
    }

    /// The bot owner or team owner, so the private host alert thread can add
    /// them as a member.
    pub fn with_host_user(mut self, user_id: Option<String>) -> Self {
        if let Some(user_id) = user_id {
            self.worker = self.worker.with_host_user(user_id);
        }
        self
    }

    pub fn with_alert_channel(mut self, channel_id: Option<String>) -> Self {
        if let Some(channel_id) = channel_id.filter(|value| !value.trim().is_empty()) {
            self.alert_channel = Some(channel_id.clone());
            self.worker = self.worker.with_alert_channel(channel_id);
        }
        self
    }

    pub fn with_fallback_channel(mut self, channel_id: Option<String>) -> Self {
        if let Some(channel_id) = channel_id.filter(|value| !value.trim().is_empty()) {
            self.fallback_channel = Some(DiscordChannelId::new(channel_id.clone()));
            self.worker = self.worker.with_fallback_channel(channel_id);
        }
        self
    }

    fn restore_check_pending(&self) -> bool {
        // A read error counts as pending: no send without a known state.
        swap_db::restore_recovery::is_pending(self.lock().conn()).unwrap_or(true)
    }

    /// True while a restore check holds every send (D-090).
    fn sending_paused(&self) -> bool {
        swap_db::restore_recovery::pending(self.lock().conn())
            .map(|pending| pending.is_some_and(|pending| !pending.send_to_others))
            .unwrap_or(true)
    }

    /// True while the restore check holds this person (D-090).
    fn holds(&self, user_id: &str) -> bool {
        swap_db::restore_recovery::holds(self.lock().conn(), user_id).unwrap_or(true)
    }

    /// Run the restore check (D-090) when one is waiting. Returns true when
    /// sending can run: the check ended, or the host chose "Send to the
    /// others" and only the unread people wait.
    pub async fn restore_check(&self) -> bool {
        if !self.restore_check_pending() {
            return true;
        }
        let outcome = crate::restore_recovery::recover(
            &self.db,
            self.discord.as_ref(),
            self.fallback_channel.as_ref(),
            self.now(),
        )
        .await;
        if let Err(error) = &outcome {
            eprintln!("restore check failed: {error}");
        }
        let runs = !self.sending_paused();
        if runs {
            self.release_people_without_cursor();
            self.wake.notify_one();
        }
        runs
    }

    /// Keep the bot account of this data, so that a restore can tell a
    /// different bot (D-090). Only when no restore check waits.
    async fn remember_bot(&self) {
        if self.restore_check_pending() {
            return;
        }
        match self.discord.current_user_id().await {
            Ok(bot) => {
                let db = self.lock();
                if let Err(error) = swap_db::restore_recovery::remember_bot_user(db.conn(), &bot.0)
                {
                    eprintln!("bot user record failed: {error}");
                }
            }
            Err(error) => eprintln!("bot user read failed: {error}"),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Db> {
        self.db
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn now(&self) -> i64 {
        self.clock.now()
    }

    /// Run the deadline tick unless the gateway is down or a backfill is
    /// pending. A file from a gateway gap can still be on time, so no expiry
    /// or decision runs before the backfill reads it.
    pub fn tick_deadlines(&self) -> Result<crate::engine::DeadlineReport, String> {
        let waiting = self.gateway_down.load(Ordering::SeqCst)
            || self.sending_paused()
            || !self
                .backfill_pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_empty();
        if waiting {
            return Ok(crate::engine::DeadlineReport::default());
        }
        let db = self.lock();
        crate::engine::tick_deadlines(&db, self.now()).map_err(|error| error.to_string())
    }

    pub async fn drain_pending(&self) -> Result<DeliveryReport, String> {
        {
            let db = self.lock();
            if let Err(error) = crate::status_post::flush_current_status_post(&db, self.now()) {
                eprintln!("status post flush failed: {error}");
            }
        }
        self.worker
            .drain(self.discord.as_ref(), self.now(), 100)
            .await
            .map_err(|error| error.to_string())
    }

    /// Record that the bot loop runs now. The next start measures an outage
    /// from this time. A run while the gateway is down must not move the
    /// time: the window starts when the gateway left Online (MSW-270).
    pub fn record_online(&self) {
        let db = self.lock();
        if self.gateway_down.load(Ordering::SeqCst) {
            return;
        }
        if let Err(error) = crate::engine::record_online(&db, self.now()) {
            eprintln!("last online record failed: {error}");
        }
    }

    /// The start sequence before the dispatch loop. Deadlines inside an
    /// outage are held first (D-054), then the backfill reads the gap, and
    /// only then the deadline tick can expire an offer or open a decision.
    pub async fn startup_recovery(&self) {
        self.remember_bot().await;
        // D-090: after a restore nothing else runs until the bot has read
        // its own DMs. The dispatch loop tries again.
        if !self.restore_check().await {
            return;
        }
        self.resume_startup().await;
    }

    /// The start sequence after the restore check.
    async fn resume_startup(&self) {
        self.startup_done.store(true, Ordering::SeqCst);
        let outage = {
            let db = self.lock();
            crate::engine::recover_outage(&db, self.now())
        };
        match outage {
            Ok(Some(outage)) => {
                self.worker
                    .notify_host(self.discord.as_ref(), &welcome_back(&outage))
                    .await;
            }
            Ok(None) => {}
            Err(error) => eprintln!("outage recovery failed: {error}"),
        }
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(BACKFILL_TIMEOUT_SECS),
            self.backfill(),
        )
        .await;
        if let Err(error) = self.tick_deadlines() {
            eprintln!("deadline tick failed: {error}");
        }
        let _ = self.drain_pending().await;
    }

    pub async fn backfill(&self) -> Result<BackfillReport, String> {
        self.backfill_users(None).await
    }

    /// Retry only the participants whose startup backfill has not succeeded.
    pub async fn retry_backfill(&self) -> Result<BackfillReport, String> {
        if self.restore_check_pending() {
            // Read the unread people again. When sending can run and the
            // startup sequence stopped at the check, run the rest once.
            if !self.restore_check().await {
                return Ok(BackfillReport::default());
            }
            if !self.startup_done.load(Ordering::SeqCst) {
                Box::pin(self.resume_startup()).await;
                return Ok(BackfillReport::default());
            }
        }
        let pending = self
            .backfill_pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if pending.is_empty() {
            return Ok(BackfillReport::default());
        }
        self.backfill_users(Some(&pending)).await
    }

    /// Read a person's private fallback thread once. The messages carry no
    /// cursor: every attachment is deduplicated by its message and id, so a
    /// restart can read the newest page again without storing a file twice.
    async fn backfill_thread(&self, user_id: &str, thread_id: &str) -> Option<usize> {
        let messages = match self
            .discord
            .fetch_channel_after(&DiscordChannelId::new(thread_id.to_string()), None)
            .await
        {
            Ok(messages) => messages,
            Err(error) if permanent_backfill_error(&error) => {
                // A deleted or unreadable thread cannot come back. Release
                // the person instead of retrying this thread forever.
                eprintln!("thread backfill gave up for one participant: {error}");
                self.finish_backfill_user(user_id);
                return Some(0);
            }
            Err(error) => {
                eprintln!("thread backfill failed for one participant: {error}");
                return None;
            }
        };
        let mut handled = 0;
        for message in messages {
            // Only the thread's participant may add a file. A host or another
            // member who can post in the private thread does not become the
            // participant.
            if message
                .author_id
                .as_ref()
                .is_some_and(|author| author.0 != user_id)
            {
                continue;
            }
            // D-123: in a thread the bot sees a link only when the message
            // mentions it and holds nothing else. Read that link after a
            // restart like the live path does (D-124).
            let mut entries = message.attachments.clone();
            if entries.is_empty()
                && let Some(link) = swap_discord::link::thread_link(&message.content)
            {
                entries.push(swap_discord::DmAttachment::link(link));
            }
            for attachment in &entries {
                if let Err(error) = self
                    .attachment(
                        user_id,
                        thread_id,
                        &message.message_id.0,
                        Author {
                            name: None,
                            handle: None,
                        },
                        attachment,
                        false,
                    )
                    .await
                {
                    eprintln!("thread backfill attachment failed: {error}");
                    return None;
                }
                handled += 1;
            }
        }
        Some(handled)
    }

    async fn backfill_users(
        &self,
        only: Option<&HashSet<String>>,
    ) -> Result<BackfillReport, String> {
        let cursors = {
            let db = self.lock();
            DmCursorRepo::list(db.conn()).map_err(|error| error.to_string())?
        };
        let threads = {
            let db = self.lock();
            FallbackThreadRepo::list_open(db.conn()).map_err(|error| error.to_string())?
        };
        // A closed join DM never creates a DM cursor, but the person still has
        // one private thread. It is enough reason to read at startup.
        let mut users: BTreeSet<String> = cursors.iter().map(|row| row.user_id.clone()).collect();
        users.extend(threads.iter().map(|row| row.user_id.clone()));
        let mut report = BackfillReport::default();
        let mut failure_event: Option<String> = None;
        for user_id in users {
            if only.is_some_and(|only| !only.contains(&user_id)) {
                continue;
            }
            if self.holds(&user_id) {
                // D-090: the restore check has not read this person yet.
                continue;
            }
            if self.left_event(&user_id)?.is_some() {
                // D-051: a person who left gets no backfill and no answer.
                self.finish_backfill_user(&user_id);
                continue;
            }
            let cursor = cursors.iter().find(|row| row.user_id == user_id);
            let channel_id = cursor
                .map(|row| row.channel_id.clone())
                .unwrap_or_else(|| "dm".to_string());
            // A person whose DMs are closed sends files in one private
            // fallback thread. Read it at startup too, so a file sent while
            // the app was off is not lost.
            let thread_id = threads
                .iter()
                .find(|row| row.user_id == user_id)
                .map(|row| row.thread_id.clone())
                .or_else(|| {
                    let db = self.lock();
                    EventRepo::open_for_user(db.conn(), &user_id)
                        .ok()
                        .flatten()
                        .and_then(|event| {
                            FallbackThreadRepo::get(db.conn(), &event.id, &user_id)
                                .ok()
                                .flatten()
                        })
                        .map(|record| record.thread_id)
                });
            let thread_handled = match thread_id.as_deref() {
                Some(thread_id) => self.backfill_thread(&user_id, thread_id).await,
                None => None,
            };
            // A thread that exists and was not read is a failed backfill, not
            // a reason to release the person.
            let thread_failed = thread_id.is_some() && thread_handled.is_none();
            let thread_ok = thread_handled.is_some();
            report.handled += thread_handled.unwrap_or(0);
            let user = DiscordUserId::new(user_id.clone());
            // R8: read at or after the cursor, not strictly after it. The
            // cursor can name a multi-file message whose later files had not
            // run before a crash; the processed-attachment ledger skips the
            // files that were stored.
            let after = cursor
                .and_then(|row| row.last_seen_message_id.as_ref())
                .map(|id| {
                    let before = id
                        .parse::<u64>()
                        .ok()
                        .filter(|value| *value > 0)
                        .map(|value| MessageId::new((value - 1).to_string()));
                    before.unwrap_or_else(|| MessageId::new(id.clone()))
                });
            let messages = match self.discord.fetch_dm_after(&user, after.as_ref()).await {
                Ok(messages) => messages,
                Err(error) => {
                    eprintln!("DM backfill failed for one participant: {error}");
                    if thread_ok && permanent_backfill_error(&error) {
                        self.finish_backfill_user(&user_id);
                        continue;
                    }
                    report.failed += 1;
                    if failure_event.is_none() {
                        let db = self.lock();
                        failure_event = EventRepo::active_for_user(db.conn(), &user_id)
                            .ok()
                            .flatten()
                            .map(|event| event.id);
                    }
                    if permanent_backfill_error(&error) {
                        self.finish_backfill_user(&user_id);
                    }
                    continue;
                }
            };
            let mut user_failed = false;
            for message in messages {
                let mut complete = true;
                for attachment in &message.files() {
                    match self
                        .attachment(
                            &user_id,
                            &channel_id,
                            &message.message_id.0,
                            // A backfilled message carries no author name.
                            // The scrub then guards the stored display name.
                            Author {
                                name: None,
                                handle: None,
                            },
                            attachment,
                            true,
                        )
                        .await
                    {
                        Ok(()) => report.handled += 1,
                        Err(error) => {
                            eprintln!("DM backfill attachment failed: {error}");
                            complete = false;
                        }
                    }
                }
                if !complete {
                    user_failed = true;
                    break;
                }
                let now = self.now();
                let db = self.lock();
                if let Err(error) = DmCursorRepo::upsert(
                    db.conn(),
                    &user_id,
                    &channel_id,
                    Some(&message.message_id.0),
                    now,
                ) {
                    eprintln!("DM backfill cursor update failed: {error}");
                    user_failed = true;
                    break;
                }
            }
            if user_failed || thread_failed {
                report.failed += 1;
            } else {
                self.finish_backfill_user(&user_id);
            }
            if (user_failed || thread_failed) && failure_event.is_none() {
                let db = self.lock();
                failure_event = EventRepo::active_for_user(db.conn(), &user_id)
                    .ok()
                    .flatten()
                    .map(|event| event.id);
            }
        }
        if report.failed > 0 {
            if !self.backfill_warned.swap(true, Ordering::SeqCst) {
                self.worker
                    .notify_host(
                        self.discord.as_ref(),
                        &format!(
                            "DM backfill failed for {} participant(s). The app will retry.",
                            report.failed
                        ),
                    )
                    .await;
                if let Some(event_id) = failure_event {
                    let db = self.lock();
                    if let Err(error) = AuditRepo::insert(
                        db.conn(),
                        &event_id,
                        self.now(),
                        "worker",
                        "backfill.failed",
                        None,
                        &format!("{{\"failed\":{}}}", report.failed),
                    ) {
                        eprintln!("backfill audit entry failed: {error}");
                    }
                }
            }
        } else {
            self.backfill_warned.store(false, Ordering::SeqCst);
        }
        self.wake.notify_one();
        Ok(report)
    }

    async fn join_seed(
        &self,
        event: &swap_db::EventRecord,
        user_id: &str,
        cursor_channel: Option<&str>,
        message_id: &str,
        author: Author<'_>,
        attachment: &DmAttachment,
    ) -> Result<(), String> {
        // A thread file has no cursor channel: it must not move the DM
        // cursor (R4 participant S4).
        let record = |message_id: &str| -> Result<(), String> {
            match cursor_channel {
                Some(channel_id) => self.update_cursor(user_id, channel_id, message_id),
                None => Ok(()),
            }
        };
        // D-110: a blocked person's file gets no answer and is never fetched.
        if self.blocked_in(&event.id, user_id)? {
            self.mark_processed(user_id, message_id, &attachment.id)?;
            record(message_id)?;
            return Ok(());
        }
        let author_name = author.name;
        let sender_names = author.names();
        let settings: EventSettings =
            serde_json::from_str(&event.settings_json).map_err(|error| error.to_string())?;
        let (participant, display_name) = {
            let db = self.lock();
            let participant = swap_db::ParticipantRepo::get(db.conn(), &event.id, user_id)
                .map_err(|error| error.to_string())?;
            let name = display_name(&db, &event.id, author_name, participant.as_ref())?;
            (participant, name)
        };
        let now = self.now();
        if attachment.size > settings.max_file_bytes {
            let refusal = SeedRefusal {
                code: "too_large",
                message: crate::copy::seed_refused_too_large(
                    attachment.size,
                    settings.max_file_bytes,
                ),
                fix: "Ask them for a smaller export, or raise the event's file limit.".to_string(),
            };
            if let Err(error) = self.record_seed_refusal(
                event,
                user_id,
                &display_name,
                &attachment.filename,
                &refusal,
                now,
            ) {
                eprintln!("seed refusal record failed: {error}");
            }
            self.notify_ask(user_id, &refusal.message).await;
            self.mark_processed(user_id, message_id, &attachment.id)?;
            record(message_id)?;
            return Ok(());
        }
        let (bytes, filename) = match self
            .download(user_id, &event.id, attachment, &settings)
            .await
        {
            Download::File(bytes, filename) => (bytes, filename),
            Download::Refused(content) => {
                self.notify_ask(user_id, &content).await;
                self.mark_processed(user_id, message_id, &attachment.id)?;
                record(message_id)?;
                return Ok(());
            }
            Download::Failed(error) => {
                self.notify_ask(
                    user_id,
                    "The seed download failed. Please send the file again.",
                )
                .await;
                return Err(error);
            }
        };
        let timezone = participant
            .as_ref()
            .map(|participant| participant.timezone.clone())
            .unwrap_or_else(|| "UTC".to_string());
        let max_handoffs = participant
            .as_ref()
            .map(|participant| participant.max_handoffs)
            .unwrap_or_else(|| maximum_tracks(&settings));
        let db = self.db.clone();
        let store = self.store.clone();
        let preparer = self.preparer.clone();
        let event_id = event.id.clone();
        let user = user_id.to_string();
        let record_name = display_name.clone();
        let outcome = tokio::task::spawn_blocking(move || {
            let db = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let sender_names: Vec<&str> = sender_names.iter().map(String::as_str).collect();
            let result = join_with_seed_from(
                &db,
                &store,
                preparer.as_ref(),
                &JoinRequest {
                    event_id: &event_id,
                    user_id: &user,
                    display_name: &display_name,
                    timezone: &timezone,
                    max_handoffs,
                    filename: &filename,
                    bytes: &bytes,
                },
                &sender_names,
                now,
            );
            // MSW-124: compare the stored seed with the starter pack. A mark
            // is host-only; the seed stays. A failed check must not fail the
            // join.
            if let Ok(join) = &result
                && let Err(error) = crate::seed_review::record_seed_review(
                    &db,
                    &store,
                    &event_id,
                    &crate::seed_review::SeedIntake {
                        track_code: &join.track_code,
                        user_id: &user,
                        display_name: &display_name,
                        filename: &filename,
                        bytes: &bytes,
                    },
                    now,
                )
            {
                eprintln!("seed pack review failed: {error}");
            }
            result
        })
        .await
        .map_err(|error| error.to_string())?;
        match outcome {
            Ok(join) => {
                // The seed is in. A queued pack ask would now look like a
                // failure, so cancel it: nothing may ask for this seed again.
                let db = self.lock();
                DeliveryRepo::cancel_pending_of_kind(
                    db.conn(),
                    &event.id,
                    user_id,
                    "pack",
                    now,
                    "the seed arrived",
                )
                .map_err(|error| error.to_string())?;
                // The host alert is a seed refusal. An accepted seed clears it.
                if let Err(error) =
                    SeedRefusalRepo::resolve_for_user(db.conn(), &event.id, user_id, now)
                {
                    eprintln!("seed refusal clear failed: {error}");
                }
                drop(db);
                // D-125: a person who joins by sending a file still gets the
                // starter pack once. The pack key keeps a second join from
                // sending it again. D-136: a held late seed gets no pack DM;
                // the public pack post covers it. A pack failure must not
                // fail the join.
                if !join.held
                    && let Err(error) = self.enqueue_pack_after_join(&event.id, user_id, true, now)
                {
                    eprintln!("join-by-file pack failed: {error}");
                }
                self.mark_processed(user_id, message_id, &attachment.id)?;
                record(message_id)?;
                Ok(())
            }
            Err(error) if terminal_join(&error) => {
                if let Some(refusal) = seed_refusal(&error, &settings)
                    && let Err(record) = self.record_seed_refusal(
                        event,
                        user_id,
                        &record_name,
                        &attachment.filename,
                        &refusal,
                        now,
                    )
                {
                    eprintln!("seed refusal record failed: {record}");
                }
                // Only a file refusal asks for a new file.
                if seed_refusal(&error, &settings).is_some() {
                    self.notify_ask(user_id, &join_message(&error, &settings))
                        .await;
                } else {
                    self.notify(user_id, &join_message(&error, &settings)).await;
                }
                self.mark_processed(user_id, message_id, &attachment.id)?;
                record(message_id)?;
                Ok(())
            }
            Err(error) => {
                self.notify_ask(user_id, SEED_NOT_STORED_RETRY).await;
                Err(error.to_string())
            }
        }
    }

    /// Record one refused seed as a host alert and in the audit (MSW-258).
    /// The key is the participant, the track, and the reason, so a retry of
    /// the same bad file keeps one alert.
    fn record_seed_refusal(
        &self,
        event: &swap_db::EventRecord,
        user_id: &str,
        name: &str,
        filename: &str,
        refusal: &SeedRefusal,
        now: i64,
    ) -> Result<(), String> {
        let db = self.lock();
        let track_code = TrackRepo::list_for_event(db.conn(), &event.id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|track| track.owner_id == user_id)
            .map(|track| track.code)
            .unwrap_or_default();
        let record = SeedRefusalRecord {
            event_id: event.id.clone(),
            user_id: user_id.to_string(),
            track_code,
            reason_code: refusal.code.to_string(),
            display_name: name.to_string(),
            filename: filename.to_string(),
            reason: refusal.message.clone(),
            fix: refusal.fix.clone(),
            created_at: now,
        };
        let is_new =
            SeedRefusalRepo::record(db.conn(), &record).map_err(|error| error.to_string())?;
        if is_new {
            AuditRepo::insert(
                db.conn(),
                &event.id,
                now,
                "Participant",
                "Seed refused",
                None,
                &serde_json::json!({
                    "userId": user_id,
                    "name": name,
                    "filename": filename,
                    "reason": refusal.message,
                    "fix": refusal.fix,
                })
                .to_string(),
            )
            .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// The answer to a join or a seed from a person whose seed is in (R4
    /// participant S1, S2). Only a `Seeded` person can replace the seed.
    fn seed_already_in(
        &self,
        event: &swap_db::EventRecord,
        membership: swap_core::Membership,
    ) -> Result<String, String> {
        let queue = serde_json::from_str::<EventSettings>(&event.settings_json)
            .is_ok_and(|settings| settings.mode == crate::settings::Mode::Queue);
        let deadline = if membership == swap_core::Membership::Seeded {
            let db = self.lock();
            RoundRepo::get(db.conn(), &event.id, 1)
                .map_err(|error| error.to_string())?
                .filter(|round| round.status == RoundStatus::Open)
                .and_then(|round| round.deadline_at)
        } else {
            None
        };
        let clock = {
            let db = self.lock();
            self.judgement_clock(db.conn(), &event.id)?
        };
        Ok(crate::copy::seed_already_in(deadline, clock, queue))
    }

    /// The host's current event when it runs and the person is not in it.
    /// Since D-117 no event takes a seed after Round 1 closes.
    fn running_event_for_stranger(
        &self,
        user_id: &str,
    ) -> Result<Option<swap_db::EventRecord>, String> {
        let db = self.lock();
        let Some(id) =
            MetaRepo::get(db.conn(), "host.current_event").map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        let Some(event) = EventRepo::get(db.conn(), &id).map_err(|error| error.to_string())? else {
            return Ok(None);
        };
        let known = swap_db::ParticipantRepo::get(db.conn(), &event.id, user_id)
            .map_err(|error| error.to_string())?
            .is_some();
        Ok((event.state == swap_core::EventState::Active && !known).then_some(event))
    }

    /// Send the starter pack to a participant who joins while Round 1 is open.
    ///
    /// The pack is enqueued in the durable outbox. A failed DM stays in the
    /// outbox for the worker and the private-thread fallback. Returns true
    /// when a pack owns the seed ask in the join DM.
    fn enqueue_pack_after_join(
        &self,
        event_id: &str,
        user_id: &str,
        seed_in: bool,
        now: i64,
    ) -> Result<bool, String> {
        let db = self.lock();
        let Some(pack) = event_pack(db.conn(), event_id).map_err(|error| error.to_string())? else {
            return Ok(false);
        };
        let settings = EventRepo::get(db.conn(), event_id)
            .map_err(|error| error.to_string())?
            .and_then(|event| serde_json::from_str::<EventSettings>(&event.settings_json).ok())
            .unwrap_or_default();
        let Some(round) =
            RoundRepo::get(db.conn(), event_id, 1).map_err(|error| error.to_string())?
        else {
            return Ok(false);
        };
        if round.status != RoundStatus::Open && !seed_in {
            return Ok(false);
        }
        let clock = crate::engine::deadline_clock(db.conn(), event_id, now)
            .map_err(|error| error.to_string())?;
        let shift = (now - clock).max(0);
        let deadline = round.deadline_at.unwrap_or(now) + shift;
        let filename =
            match EventRepo::get(db.conn(), event_id).map_err(|error| error.to_string())? {
                Some(event) => {
                    crate::engine::delivered_pack_name(db.conn(), &event, user_id, &pack.filename)
                        .map_err(|error| error.to_string())?
                }
                None => pack.filename.clone(),
            };
        let delivery = PendingDelivery::Pack {
            user_id: user_id.to_string(),
            sha256: pack.sha256.clone(),
            caption: if seed_in {
                crate::engine::pack_after_file_caption(&filename, &settings.track_extensions())
            } else {
                // Judge the shifted deadline at the real clock, so a deadline
                // that already passed before the pause still reads as passed
                // (D-126).
                pack_caption(&filename, deadline, now, &settings.track_extensions())
            },
            filename,
        };
        enqueue_pending(db.conn(), event_id, &delivery, now).map_err(|error| error.to_string())?;
        drop(db);
        self.wake.notify_one();
        Ok(true)
    }

    /// A file in a private fallback thread. The thread must belong to the
    /// author and to an event that is still open; any other guild file is
    /// ignored before it reaches intake.
    async fn handle_thread_attachment(
        &self,
        user_id: &DiscordUserId,
        channel_id: &DiscordChannelId,
        message_id: &str,
        author: Author<'_>,
        attachment: &DmAttachment,
    ) -> Result<(), String> {
        let mapped = {
            let db = self.lock();
            FallbackThreadRepo::participant_for_thread(db.conn(), &channel_id.0)
                .map_err(|error| error.to_string())?
        };
        let Some((_event_id, owner)) = mapped else {
            return Ok(());
        };
        if owner != user_id.0 {
            return Ok(());
        }
        // A file in the thread takes the same path as a DM file, so a Draft
        // event, a closed round, or a removed person gets the same answer
        // instead of silence. The thread has no DM cursor.
        self.attachment(
            &user_id.0,
            &channel_id.0,
            message_id,
            author,
            attachment,
            false,
        )
        .await
    }

    /// The reason a link cannot take a file now, or `None`. It mirrors
    /// `submit_inner`: a submitted turn past its deadline does not download
    /// just as it does not store, and a track that moved on refuses too. The
    /// copy then matches the attachment path.
    fn link_refusal(
        &self,
        event: &swap_db::EventRecord,
        assignment: &swap_db::AssignmentRecord,
        message_id: &str,
    ) -> Result<Option<EngineError>, String> {
        let db = self.lock();
        let conn = db.conn();
        if assignment.status == swap_core::AssignmentStatus::Submitted
            && AssignmentRepo::has_later_turn(
                conn,
                &event.id,
                &assignment.track_code,
                assignment.round,
            )
            .map_err(|error| error.to_string())?
        {
            return Ok(Some(EngineError::TurnMovedOn(crate::copy::turn_name(
                conn, assignment,
            ))));
        }
        // D-126: the pause clock judges the message's own send time.
        let clock = crate::engine::deadline_clock(conn, &event.id, self.now())
            .map_err(|error| error.to_string())?;
        let sent_at = message_sent_at(message_id)
            .map_or(self.now(), |sent_at| sent_at.min(self.now()))
            .min(clock);
        let past_deadline =
            EventRepo::round_model(conn, &event.id).map_err(|error| error.to_string())? == 1
                && assignment
                    .due_at
                    .is_some_and(|due_at| sent_at > due_at + crate::clock::CLOCK_SKEW_SECS);
        if past_deadline
            && assignment.status != swap_core::AssignmentStatus::Claimed
            && HostDecisionRepo::open_for_assignment(conn, &assignment.id, "overdue")
                .map_err(|error| error.to_string())?
                .is_none()
            && !crate::engine::is_held(
                &crate::engine::outage_holds(conn, &event.id).map_err(|error| error.to_string())?,
                assignment.due_at,
            )
        {
            return Ok(Some(EngineError::DeadlinePassed));
        }
        Ok(None)
    }

    /// A message with no visible file in a private fallback thread (D-121).
    /// Discord hides a guild message's file from the bot unless the message
    /// mentions the bot, so the person gets a hint, at most once a day for
    /// each thread (D-122). Any other channel, and a thread of someone else,
    /// gets nothing.
    async fn handle_thread_message(
        &self,
        user_id: &DiscordUserId,
        channel_id: &DiscordChannelId,
    ) -> Result<(), String> {
        let hint_key = format!("thread_hint:{}", channel_id.0);
        {
            let db = self.lock();
            let Some((event_id, owner)) =
                FallbackThreadRepo::participant_for_thread(db.conn(), &channel_id.0)
                    .map_err(|error| error.to_string())?
            else {
                return Ok(());
            };
            if owner != user_id.0 || !event_takes_files(db.conn(), &event_id)? {
                return Ok(());
            }
            // D-122: at most one hint a day for each thread.
            if MetaRepo::get(db.conn(), &hint_key)
                .map_err(|error| error.to_string())?
                .and_then(|raw| raw.parse::<i64>().ok())
                .is_some_and(|last| self.now() - last < HINT_EVERY_SECS)
            {
                return Ok(());
            }
        }
        let bot = self.discord.current_user_id().await.ok();
        let content = crate::copy::thread_file_hint(bot.as_ref().map(|bot| bot.0.as_str()));
        match self
            .discord
            .send_channel_message(
                channel_id,
                swap_discord::OutboundMessage {
                    content,
                    buttons: Vec::new(),
                    selects: Vec::new(),
                    nonce: None,
                },
            )
            .await
        {
            Ok(_) => {
                let db = self.lock();
                MetaRepo::set(db.conn(), &hint_key, &self.now().to_string())
                    .map_err(|error| error.to_string())?;
                Ok(())
            }
            Err(error) => Err(error.to_string()),
        }
    }

    /// D-122: a DM with text and no file gets one hint a day for each
    /// person. A blocked person with no event of their own gets nothing
    /// (D-110). The outbox key is the day, so the same text can go again the
    /// next day.
    async fn handle_dm_text(&self, user_id: &str) -> Result<(), String> {
        let key = format!("dm_text_hint:{user_id}");
        {
            let db = self.lock();
            let last = MetaRepo::get(db.conn(), &key)
                .map_err(|error| error.to_string())?
                .and_then(|raw| raw.parse::<i64>().ok());
            if last.is_some_and(|last| self.now() - last < HINT_EVERY_SECS) {
                return Ok(());
            }
            if crate::blocks::is_blocked_anywhere(db.conn(), user_id)
                .map_err(|error| error.to_string())?
            {
                return Ok(());
            }
            MetaRepo::set(db.conn(), &key, &self.now().to_string())
                .map_err(|error| error.to_string())?;
        }
        self.notify_once(
            user_id,
            crate::copy::DM_TEXT_HINT,
            &format!("dm_text_hint:{}", self.now() / HINT_EVERY_SECS),
        )
        .await;
        Ok(())
    }

    /// Download one file. An attachment comes from the Discord CDN. A link
    /// goes through the link checks, and its bytes must be a known file type
    /// before the intake runs (D-120). The audit records the link host only.
    async fn download(
        &self,
        user_id: &str,
        event_id: &str,
        attachment: &DmAttachment,
        settings: &EventSettings,
    ) -> Download {
        let max_bytes = settings.max_file_bytes;
        if !attachment.is_link() {
            return match self.fetcher.fetch(&attachment.url, max_bytes).await {
                Ok(bytes) => Download::File(bytes, attachment.filename.clone()),
                Err(error) => Download::Failed(error.to_string()),
            };
        }
        // S1: a link can take a while, so the person hears at once that the
        // bot has it.
        self.notify(user_id, crate::copy::LINK_DOWNLOADING).await;
        let result = match self.fetcher.fetch_link(&attachment.url, max_bytes).await {
            Ok(bytes) => {
                let extension = attachment
                    .filename
                    .rsplit_once('.')
                    .map(|(_, extension)| extension.to_ascii_lowercase())
                    .unwrap_or_default();
                match swap_files::detect_kind(&bytes, &extension) {
                    swap_files::FileKind::Unknown if looks_like_web_page(&bytes) => {
                        Err(("web_page", crate::copy::LINK_WEB_PAGE.to_string()))
                    }
                    // S5: a real file of a type the event cannot use.
                    swap_files::FileKind::Unknown => Err((
                        "unknown_type",
                        crate::copy::link_unknown_type(&settings.track_extensions()),
                    )),
                    kind if kind.matches_extension(&extension) => {
                        Ok((bytes, attachment.filename.clone()))
                    }
                    kind => Ok((bytes, format!("link.{}", kind_extension(kind)))),
                }
            }
            Err(error) => Err(link_refusal_copy(&error, max_bytes)),
        };
        let outcome = match &result {
            Ok(_) => "downloaded",
            Err((code, _)) => code,
        };
        {
            let db = self.lock();
            if let Err(error) = AuditRepo::insert(
                db.conn(),
                event_id,
                self.now(),
                "Participant",
                "File link used",
                None,
                &serde_json::json!({
                    "host": swap_discord::link_host(&attachment.url),
                    "result": outcome,
                })
                .to_string(),
            ) {
                eprintln!("link audit failed: {error}");
            }
        }
        match result {
            Ok((bytes, filename)) => Download::File(bytes, filename),
            Err((_, content)) => Download::Refused(content),
        }
    }

    async fn handle_attachment(
        &self,
        user_id: &DiscordUserId,
        channel_id: &DiscordChannelId,
        message_id: &str,
        author: Author<'_>,
        attachment: &DmAttachment,
    ) -> Result<(), String> {
        self.attachment(
            &user_id.0,
            &channel_id.0,
            message_id,
            author,
            attachment,
            true,
        )
        .await
    }

    async fn attachment(
        &self,
        user_id: &str,
        channel_id: &str,
        message_id: &str,
        author: Author<'_>,
        attachment: &DmAttachment,
        record_cursor: bool,
    ) -> Result<(), String> {
        // A thread has no DM cursor. Updating the shared cursor from a
        // thread message could hide an older unread DM.
        let record = |message_id: &str| -> Result<(), String> {
            if record_cursor {
                self.update_cursor(user_id, channel_id, message_id)
            } else {
                Ok(())
            }
        };
        {
            let db = self.lock();
            if ProcessedAttachmentRepo::is_processed(db.conn(), user_id, message_id, &attachment.id)
                .map_err(|error| error.to_string())?
            {
                return Ok(());
            }
        }
        // D-122 (amends D-121): a link takes the same path as an attachment
        // and gets the same answer. Only a person who can send a file now
        // makes the bot download it; the guard is before the edit download.
        // D-110: a blocked person with no event of their own to send to gets
        // no answer at all, whatever the file. A person who is in another
        // event still sends its file normally; the event's own check below
        // decides.
        {
            let db = self.lock();
            let no_event = EventRepo::active_for_user(db.conn(), user_id)
                .map_err(|error| error.to_string())?
                .is_none()
                && EventRepo::open_for_user(db.conn(), user_id)
                    .map_err(|error| error.to_string())?
                    .is_none();
            if no_event
                && crate::blocks::is_blocked_anywhere(db.conn(), user_id)
                    .map_err(|error| error.to_string())?
            {
                drop(db);
                self.mark_processed(user_id, message_id, &attachment.id)?;
                record(message_id)?;
                return Ok(());
            }
        }
        if let Some(left) = self.left_event(user_id)? {
            // D-110: a blocked person's file gets no answer at all. D-051: a
            // person who left gets one direct answer, and nothing else.
            if !self.blocked_in(&left.id, user_id)? && !self.blocked_everywhere(user_id)? {
                self.notify_with(
                    user_id,
                    LEFT_FILE_TEXT,
                    crate::delivery::restore_ask_button(&left.id),
                )
                .await;
            }
            self.mark_processed(user_id, message_id, &attachment.id)?;
            record(message_id)?;
            return Ok(());
        }
        let event = {
            let active = {
                let db = self.lock();
                EventRepo::active_for_user(db.conn(), user_id).map_err(|error| error.to_string())?
            };
            if let Some(event) = active {
                event
            } else {
                let signup = {
                    let db = self.lock();
                    EventRepo::signup_event(db.conn()).map_err(|error| error.to_string())?
                };
                if let Some(event) = signup {
                    if !message_is_current(message_id, event.created_at) {
                        self.notify(
                            user_id,
                            "That seed is older than the current signup. Send the seed again.",
                        )
                        .await;
                        self.mark_processed(user_id, message_id, &attachment.id)?;
                        record(message_id)?;
                        return Ok(());
                    }
                    let other = {
                        let db = self.lock();
                        EventRepo::open_for_user(db.conn(), user_id)
                            .map_err(|error| error.to_string())?
                    };
                    if other.as_ref().is_some_and(|other| other.id != event.id) {
                        self.notify(
                            user_id,
                            "You are already in an event that has not started. Wait for it to start or leave it before you send another seed.",
                        )
                        .await;
                        self.mark_processed(user_id, message_id, &attachment.id)?;
                        record(message_id)?;
                        return Ok(());
                    }
                    let participant = {
                        let db = self.lock();
                        swap_db::ParticipantRepo::get(db.conn(), &event.id, user_id)
                            .map_err(|error| error.to_string())?
                    };
                    match participant
                        .as_ref()
                        .map(|participant| participant.membership)
                    {
                        None | Some(swap_core::Membership::SignedUp) => {
                            return self
                                .join_seed(
                                    &event,
                                    user_id,
                                    record_cursor.then_some(channel_id),
                                    message_id,
                                    author,
                                    attachment,
                                )
                                .await;
                        }
                        Some(swap_core::Membership::Seeded) => {
                            return self
                                .join_seed(
                                    &event,
                                    user_id,
                                    record_cursor.then_some(channel_id),
                                    message_id,
                                    author,
                                    attachment,
                                )
                                .await;
                        }
                        Some(swap_core::Membership::Active) => {
                            let text =
                                self.seed_already_in(&event, swap_core::Membership::Active)?;
                            self.notify(user_id, &text).await;
                            self.mark_processed(user_id, message_id, &attachment.id)?;
                            record(message_id)?;
                            return Ok(());
                        }
                        Some(swap_core::Membership::Left) => {
                            self.notify_with(
                                user_id,
                                LEFT_FILE_TEXT,
                                crate::delivery::restore_ask_button(&event.id),
                            )
                            .await;
                            self.mark_processed(user_id, message_id, &attachment.id)?;
                            record(message_id)?;
                            return Ok(());
                        }
                        Some(swap_core::Membership::Removed) => {
                            self.notify(user_id, crate::leave::REMOVED_FILE_TEXT).await;
                            self.mark_processed(user_id, message_id, &attachment.id)?;
                            record(message_id)?;
                            return Ok(());
                        }
                    }
                }
                // A paused signup still takes a seed. The clock is frozen,
                // not the seed round (D-055). A newcomer has no participant
                // row yet, so fall back to the host's current paused event
                // with Round 1 open, the same lookup that `/swap join` uses
                // (D-126, R9-1).
                let paused_signup = {
                    let db = self.lock();
                    let conn = db.conn();
                    let open = EventRepo::open_for_user(conn, user_id)
                        .map_err(|error| error.to_string())?;
                    let is_paused_signup = |event: &swap_db::EventRecord| {
                        event.state == swap_core::EventState::Paused
                            && RoundRepo::get(conn, &event.id, 1)
                                .ok()
                                .flatten()
                                .is_some_and(|round| round.status == RoundStatus::Open)
                    };
                    match open {
                        Some(event) => is_paused_signup(&event).then_some(event),
                        None => MetaRepo::get(conn, "host.current_event")
                            .map_err(|error| error.to_string())?
                            .and_then(|id| EventRepo::get(conn, &id).ok().flatten())
                            .filter(is_paused_signup),
                    }
                };
                if let Some(event) = paused_signup {
                    let participant = {
                        let db = self.lock();
                        swap_db::ParticipantRepo::get(db.conn(), &event.id, user_id)
                            .map_err(|error| error.to_string())?
                    };
                    match participant
                        .as_ref()
                        .map(|participant| participant.membership)
                    {
                        None
                        | Some(swap_core::Membership::SignedUp)
                        | Some(swap_core::Membership::Seeded) => {
                            return self
                                .join_seed(
                                    &event,
                                    user_id,
                                    record_cursor.then_some(channel_id),
                                    message_id,
                                    author,
                                    attachment,
                                )
                                .await;
                        }
                        Some(swap_core::Membership::Active) => {
                            let text =
                                self.seed_already_in(&event, swap_core::Membership::Active)?;
                            self.notify(user_id, &text).await;
                            self.mark_processed(user_id, message_id, &attachment.id)?;
                            record(message_id)?;
                            return Ok(());
                        }
                        Some(swap_core::Membership::Left) => {
                            self.notify_with(
                                user_id,
                                LEFT_FILE_TEXT,
                                crate::delivery::restore_ask_button(&event.id),
                            )
                            .await;
                            self.mark_processed(user_id, message_id, &attachment.id)?;
                            record(message_id)?;
                            return Ok(());
                        }
                        Some(swap_core::Membership::Removed) => {
                            self.notify(user_id, crate::leave::REMOVED_FILE_TEXT).await;
                            self.mark_processed(user_id, message_id, &attachment.id)?;
                            record(message_id)?;
                            return Ok(());
                        }
                    }
                }
                // The seed round is closed, but the person is still in the
                // event. Their file is not a new seed; say so and keep their
                // state. A late-seed queue event is checked next.
                let closed_event = {
                    let db = self.lock();
                    EventRepo::open_for_user(db.conn(), user_id)
                        .map_err(|error| error.to_string())?
                };
                if let Some(closed_event) = closed_event {
                    let participant = {
                        let db = self.lock();
                        swap_db::ParticipantRepo::get(db.conn(), &closed_event.id, user_id)
                            .map_err(|error| error.to_string())?
                    };
                    let queue = serde_json::from_str::<EventSettings>(&closed_event.settings_json)
                        .is_ok_and(|settings| settings.mode == crate::settings::Mode::Queue);
                    if participant.is_some() && closed_event.state == swap_core::EventState::Draft {
                        // Item 21: an early signup sent a seed before Round 1
                        // opened. The file is not kept; the bot says when.
                        self.notify(user_id, crate::copy::seed_before_round_one(queue))
                            .await;
                        self.mark_processed(user_id, message_id, &attachment.id)?;
                        record(message_id)?;
                        return Ok(());
                    }
                    if participant.is_some() {
                        let owned = {
                            let db = self.lock();
                            TrackRepo::list_for_event(db.conn(), &closed_event.id)
                                .map_err(|error| error.to_string())?
                                .into_iter()
                                .find(|track| track.owner_id == user_id)
                        };
                        let closed = crate::copy::first_step_closed(queue);
                        let content = match owned {
                            Some(_) => format!(
                                "{closed}, so your file was not stored. Your seed stays as it is."
                            ),
                            None if queue => format!(
                                "{closed}, so your file was not stored. Ask the host to add you when a track needs you."
                            ),
                            None => format!(
                                "{closed}, so your file was not stored. You can still step in when no one else can take a track."
                            ),
                        };
                        self.notify_ask(user_id, &content).await;
                        self.mark_processed(user_id, message_id, &attachment.id)?;
                        record(message_id)?;
                        return Ok(());
                    }
                }
                // D-058/D-125: a removed person gets the removal truth and no
                // restore ask, not "there is no active swap event".
                let removed = {
                    let db = self.lock();
                    EventRepo::removed_for_user(db.conn(), user_id)
                        .map_err(|error| error.to_string())?
                };
                if let Some(removed) = removed {
                    if !self.blocked_in(&removed.id, user_id)? {
                        self.notify(user_id, crate::leave::REMOVED_FILE_TEXT).await;
                    }
                    self.mark_processed(user_id, message_id, &attachment.id)?;
                    record(message_id)?;
                    return Ok(());
                }
                // D-117: a running event takes no new seed in either mode.
                // D-118/D-126: the host add is the way in for a late person,
                // so the answer names it (R7 participant S7).
                if self.running_event_for_stranger(user_id)?.is_some() {
                    self.notify(
                        user_id,
                        "This event takes no new seeds. Ask the host to add you.",
                    )
                    .await;
                    self.mark_processed(user_id, message_id, &attachment.id)?;
                    record(message_id)?;
                    return Ok(());
                }
                // R4 participant S7: before Round 1 opens, a person can
                // still join with the command.
                let draft = {
                    let db = self.lock();
                    MetaRepo::get(db.conn(), "host.current_event")
                        .map_err(|error| error.to_string())?
                        .and_then(|id| EventRepo::get(db.conn(), &id).ok().flatten())
                        .filter(|event| event.state == swap_core::EventState::Draft)
                };
                let revealed = {
                    let db = self.lock();
                    EventRepo::revealed_for_user(db.conn(), user_id)
                        .map_err(|error| error.to_string())?
                };
                let answer = match draft {
                    Some(event) => crate::copy::join_first(
                        serde_json::from_str::<EventSettings>(&event.settings_json)
                            .is_ok_and(|settings| settings.mode == crate::settings::Mode::Queue),
                    ),
                    // The event ended: asking the host to add them cannot work.
                    None if !revealed.is_empty() => {
                        "This swap is over. Your reveal message has your credits."
                    }
                    None => crate::copy::seed_refused_no_event(),
                };
                self.notify(user_id, answer).await;
                self.mark_processed(user_id, message_id, &attachment.id)?;
                record(message_id)?;
                return Ok(());
            }
        };

        // D-110: a file for an event that blocks this person gets no answer.
        // It is marked done, so a backfill does not fetch it either. A file
        // for another event is handled as usual.
        if self.blocked_in(&event.id, user_id)? {
            self.mark_processed(user_id, message_id, &attachment.id)?;
            record(message_id)?;
            return Ok(());
        }
        let assignment = {
            let db = self.lock();
            AssignmentRepo::latest_for_participant(db.conn(), &event.id, user_id)
                .map_err(|error| error.to_string())?
        };
        let Some(assignment) = assignment.filter(|assignment| {
            matches!(
                assignment.status,
                swap_core::AssignmentStatus::Claimed
                    | swap_core::AssignmentStatus::Overdue
                    | swap_core::AssignmentStatus::Submitted
            )
        }) else {
            // R6 participant S10: a file after an auto-skip or a host miss
            // names the turn that ended. The person had a track, so "no
            // active track" is false.
            let ended = {
                let db = self.lock();
                AssignmentRepo::latest_for_participant(db.conn(), &event.id, user_id)
                    .map_err(|error| error.to_string())?
                    .filter(|assignment| {
                        assignment.status == swap_core::AssignmentStatus::SkippedAfterClaim
                    })
                    .map(|assignment| crate::copy::turn_name(db.conn(), &assignment))
            };
            let content = match ended {
                Some(turn) => crate::copy::turn_ended(turn),
                None => {
                    "You have no active track. Claim an offer before you send a file.".to_string()
                }
            };
            self.notify(user_id, &content).await;
            self.mark_processed(user_id, message_id, &attachment.id)?;
            return Ok(());
        };
        let cutoff = assignment.claimed_at.unwrap_or(assignment.offered_at);
        if !message_is_current(message_id, cutoff) {
            self.notify_ask(
                user_id,
                "That file is older than your current track. Send the file again if it is your current edit.",
            )
            .await;
            self.mark_processed(user_id, message_id, &attachment.id)?;
            return Ok(());
        }
        let settings: EventSettings =
            serde_json::from_str(&event.settings_json).map_err(|error| error.to_string())?;
        if attachment.size > settings.max_file_bytes {
            self.notify_ask(
                user_id,
                &crate::copy::seed_refused_too_large(attachment.size, settings.max_file_bytes),
            )
            .await;
            self.mark_processed(user_id, message_id, &attachment.id)?;
            return Ok(());
        }

        // D-121, D-122: the bot downloads a link only for a turn that can
        // take a file. The same reason as the attachment path decides, so a
        // submitted turn past its deadline is not fetched.
        if attachment.is_link()
            && let Some(error) = self.link_refusal(&event, &assignment, message_id)?
        {
            self.notify(user_id, &submit_message(&error, &settings))
                .await;
            self.mark_processed(user_id, message_id, &attachment.id)?;
            record(message_id)?;
            return Ok(());
        }
        // R8 link order: a file is stored by the message that carried it,
        // never by the time the download finished. An older message cannot
        // replace a newer file, so a slow link cannot overwrite a newer
        // attachment that arrived meanwhile. R10-1: the message id keeps the
        // order of two messages in the same millisecond.
        let source_sent = message_order_id(message_id);
        let stale = {
            let db = self.lock();
            let latest = latest_file_source(db.conn(), &event.id, &assignment.track_code)
                .map_err(|error| error.to_string())?;
            source_is_older(source_sent, latest)
        };
        if stale {
            self.notify(user_id, OLDER_FILE_TEXT).await;
            self.mark_processed(user_id, message_id, &attachment.id)?;
            record(message_id)?;
            return Ok(());
        }
        enum FileAttempt {
            Stored,
            Stale,
        }
        let (bytes, filename) = match self
            .download(user_id, &event.id, attachment, &settings)
            .await
        {
            Download::File(bytes, filename) => (bytes, filename),
            Download::Refused(content) => {
                self.notify_ask(user_id, &content).await;
                self.mark_processed(user_id, message_id, &attachment.id)?;
                record(message_id)?;
                return Ok(());
            }
            Download::Failed(error) => {
                self.notify_ask(
                    user_id,
                    "The file download failed. Please send the file again.",
                )
                .await;
                return Err(error);
            }
        };

        let db = self.db.clone();
        let store = self.store.clone();
        let preparer = self.preparer.clone();
        let event_id = event.id.clone();
        let user = user_id.to_string();
        let source_message = message_id.to_string();
        let source_attachment = attachment.id.clone();
        let track_code = assignment.track_code.clone();
        let sender_names = author.names();
        let now = self.now();
        let outcome = tokio::task::spawn_blocking(move || {
            let db = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let latest = latest_file_source(db.conn(), &event_id, &track_code)?;
            if source_is_older(source_sent, latest) {
                return Ok(FileAttempt::Stale);
            }
            let sender_names: Vec<&str> = sender_names.iter().map(String::as_str).collect();
            submit_attachment(
                &db,
                &store,
                preparer.as_ref(),
                &SubmitRequest {
                    event_id: &event_id,
                    user_id: &user,
                    filename: &filename,
                    bytes: &bytes,
                },
                SubmissionSource {
                    message_id: &source_message,
                    attachment_id: &source_attachment,
                    sender_names: &sender_names,
                },
                now,
            )?;
            if let Some(sent_at) = source_sent {
                remember_file_source(db.conn(), &event_id, &track_code, sent_at)?;
            }
            Ok(FileAttempt::Stored)
        })
        .await
        .map_err(|error| error.to_string())?;

        match outcome {
            Ok(FileAttempt::Stored) | Err(EngineError::AttachmentAlreadyProcessed) => {
                record(message_id)?;
                self.refresh_track_card(&event.id, user_id).await;
                Ok(())
            }
            Ok(FileAttempt::Stale) => {
                self.notify(user_id, OLDER_FILE_TEXT).await;
                self.mark_processed(user_id, message_id, &attachment.id)?;
                record(message_id)?;
                Ok(())
            }
            Err(EngineError::StaleFile) => {
                // R11: a host add committed while this file was prepared.
                self.notify(user_id, OLDER_FILE_TEXT).await;
                self.mark_processed(user_id, message_id, &attachment.id)?;
                record(message_id)?;
                Ok(())
            }
            Err(error) if terminal_submit(&error) => {
                self.notify(user_id, &submit_message(&error, &settings))
                    .await;
                self.mark_processed(user_id, message_id, &attachment.id)?;
                record(message_id)?;
                Ok(())
            }
            Err(error) => {
                self.notify_ask(user_id, EDIT_NOT_STORED).await;
                Err(error.to_string())
            }
        }
    }

    /// `/swap join` takes no option (D-086). The join DM asks for the track
    /// count with buttons.
    async fn handle_join(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        author_name: Option<&str>,
        upload_limit: Option<u64>,
    ) -> Result<(), String> {
        // Item 21: a person can sign up before Round 1 opens (Draft) and while
        // it is open (signup). D-126: a paused signup still takes a new person,
        // because the clock is frozen, not the seed round.
        let mut event = {
            let db = self.lock();
            EventRepo::joinable_event(db.conn()).map_err(|error| error.to_string())?
        };
        if event.is_none() {
            event = {
                let db = self.lock();
                let conn = db.conn();
                let paused = MetaRepo::get(conn, "host.current_event")
                    .map_err(|error| error.to_string())?
                    .and_then(|id| EventRepo::get(conn, &id).ok().flatten())
                    .filter(|candidate| candidate.state == swap_core::EventState::Paused);
                match paused {
                    Some(candidate)
                        if swap_db::ParticipantRepo::get(conn, &candidate.id, user_id)
                            .map_err(|error| error.to_string())?
                            .is_none()
                            && RoundRepo::get(conn, &candidate.id, 1)
                                .map_err(|error| error.to_string())?
                                .is_some_and(|round| round.status == RoundStatus::Open) =>
                    {
                        Some(candidate)
                    }
                    _ => None,
                }
            };
        }
        let Some(event) = event else {
            // The seed round closed, but the person is still in the event.
            // `/swap join` must answer their state, never treat them as a
            // stranger.
            let open = {
                let db = self.lock();
                EventRepo::open_for_user(db.conn(), user_id).map_err(|error| error.to_string())?
            };
            if let Some(open) = open {
                let participant = {
                    let db = self.lock();
                    swap_db::ParticipantRepo::get(db.conn(), &open.id, user_id)
                        .map_err(|error| error.to_string())?
                };
                if let Some(participant) = participant {
                    // D-058/D-125: a removed person never reads a leave
                    // sentence. Only the host can add them back.
                    if participant.membership == swap_core::Membership::Removed {
                        self.notify(user_id, crate::leave::REMOVED_REPLY).await;
                        return Ok(());
                    }
                    let owned = {
                        let db = self.lock();
                        TrackRepo::list_for_event(db.conn(), &open.id)
                            .map_err(|error| error.to_string())?
                            .into_iter()
                            .find(|track| track.owner_id == user_id)
                    };
                    let settings: EventSettings =
                        serde_json::from_str(&open.settings_json).unwrap_or_default();
                    let open_round = {
                        let db = self.lock();
                        RoundRepo::open_for_event(db.conn(), &open.id)
                            .map_err(|error| error.to_string())?
                    };
                    let fill_in = participant.role == swap_core::Role::FillIn;
                    let queue = settings.mode == crate::settings::Mode::Queue;
                    let queue_phase = if queue {
                        let db = self.lock();
                        crate::engine::queue_phase_in(db.conn(), &open.id, open.state, self.now())
                            .ok()
                    } else {
                        None
                    };
                    let (clock, shift) = {
                        let db = self.lock();
                        let clock = self.judgement_clock(db.conn(), &open.id)?;
                        (clock, self.now() - clock)
                    };
                    let seed_pending = {
                        let db = self.lock();
                        swap_db::LateSeedRepo::pending_for_user(db.conn(), user_id)
                            .map_err(|error| error.to_string())?
                            .is_some()
                    };
                    let mut content = crate::copy::joined_phase(crate::copy::JoinPhase {
                        state: open.state,
                        open_round: open_round.as_ref(),
                        queue,
                        queue_phase,
                        has_seed: owned.is_some(),
                        replaceable: participant.membership == swap_core::Membership::Seeded,
                        may_seed: !fill_in,
                        seed_pending,
                        now: clock,
                        shift,
                    });
                    if fill_in && owned.is_none() {
                        content.push(' ');
                        content.push_str(crate::copy::fill_in_notice());
                    }
                    self.notify(user_id, &crate::copy::name_event(&open.name, &content))
                        .await;
                    return Ok(());
                }
            }
            let removed = {
                let db = self.lock();
                EventRepo::removed_for_user(db.conn(), user_id)
                    .map_err(|error| error.to_string())?
            };
            if removed.is_some() {
                self.notify(user_id, crate::leave::REMOVED_REPLY).await;
                return Ok(());
            }
            let revealed = {
                let db = self.lock();
                EventRepo::revealed_for_user(db.conn(), user_id)
                    .map_err(|error| error.to_string())?
            };
            if revealed.is_empty() {
                self.notify(user_id, crate::copy::join_refused_closed())
                    .await;
            } else {
                self.notify(
                    user_id,
                    "This swap is over. Your reveal message has your credits.",
                )
                .await;
            }
            return Ok(());
        };
        let active = {
            let db = self.lock();
            EventRepo::active_for_user(db.conn(), user_id).map_err(|error| error.to_string())?
        };
        if active.is_some() {
            self.notify(
                user_id,
                "You are already in an active event. Wait for it to end or leave it before you join another.",
            )
            .await;
            return Ok(());
        }
        let other = {
            let db = self.lock();
            EventRepo::open_for_user(db.conn(), user_id).map_err(|error| error.to_string())?
        };
        if other.as_ref().is_some_and(|other| other.id != event.id) {
            self.notify(
                user_id,
                "You are already in an event that has not started. Wait for it to start or leave it before you join another.",
            )
            .await;
            return Ok(());
        }
        let participant = {
            let db = self.lock();
            swap_db::ParticipantRepo::get(db.conn(), &event.id, user_id)
                .map_err(|error| error.to_string())?
        };
        match participant
            .as_ref()
            .map(|participant| participant.membership)
        {
            Some(membership @ (swap_core::Membership::Seeded | swap_core::Membership::Active)) => {
                // D-124: a seeded person who runs `/swap join` again reads
                // the real phase, not a build state from another phase.
                let owned = {
                    let db = self.lock();
                    TrackRepo::list_for_event(db.conn(), &event.id)
                        .map_err(|error| error.to_string())?
                        .into_iter()
                        .any(|track| track.owner_id == user_id)
                };
                let settings: EventSettings =
                    serde_json::from_str(&event.settings_json).unwrap_or_default();
                let open_round = {
                    let db = self.lock();
                    RoundRepo::open_for_event(db.conn(), &event.id)
                        .map_err(|error| error.to_string())?
                };
                let (clock, shift) = {
                    let db = self.lock();
                    let clock = self.judgement_clock(db.conn(), &event.id)?;
                    (clock, self.now() - clock)
                };
                let fill_in = participant
                    .as_ref()
                    .is_some_and(|person| person.role == swap_core::Role::FillIn);
                let seed_pending = {
                    let db = self.lock();
                    swap_db::LateSeedRepo::pending_for_user(db.conn(), user_id)
                        .map_err(|error| error.to_string())?
                        .is_some()
                };
                let mut content = crate::copy::joined_phase(crate::copy::JoinPhase {
                    state: event.state,
                    open_round: open_round.as_ref(),
                    queue: settings.mode == crate::settings::Mode::Queue,
                    queue_phase: if settings.mode == crate::settings::Mode::Queue {
                        let db = self.lock();
                        crate::engine::queue_phase_in(db.conn(), &event.id, event.state, self.now())
                            .ok()
                    } else {
                        None
                    },
                    has_seed: owned,
                    replaceable: membership == swap_core::Membership::Seeded,
                    may_seed: !fill_in,
                    seed_pending,
                    now: clock,
                    shift,
                });
                if fill_in && !owned {
                    content.push(' ');
                    content.push_str(crate::copy::fill_in_notice());
                }
                self.notify_ask(user_id, &crate::copy::name_event(&event.name, &content))
                    .await;
                return Ok(());
            }
            Some(swap_core::Membership::Removed) => {
                self.notify(user_id, crate::leave::REMOVED_REPLY).await;
                return Ok(());
            }
            // The slash-command gate answers a left person before this
            // handler runs, so this arm must not reply again.
            Some(swap_core::Membership::Left) => return Ok(()),
            Some(swap_core::Membership::SignedUp) | None => {}
        }
        let settings: EventSettings =
            serde_json::from_str(&event.settings_json).unwrap_or_default();
        let picks = picks_tracks(&settings);
        // D-125: the join DM and the picker read the same bound. In queue
        // mode that is the real claim cap, not the rounds bound.
        let tracks_in_event = {
            let db = self.lock();
            TrackRepo::list_for_event(db.conn(), &event.id)
                .map_err(|error| error.to_string())?
                .len()
        };
        let maximum = crate::preferences::join_cap(&settings, tracks_in_event);
        let max_handoffs = participant
            .as_ref()
            .map(|participant| participant.max_handoffs)
            .unwrap_or(maximum.unwrap_or(MAX_TRACKS));
        // D-090: a person that a restored backup does not know may have had
        // tracks after the backup. Read their DMs before the join.
        let late_read = if participant.is_none() {
            match crate::restore_recovery::read_before_join(
                &self.db,
                self.discord.as_ref(),
                &event.id,
                user_id,
            )
            .await
            .map_err(|error| error.to_string())?
            {
                Some(Ok(contents)) => Some(contents),
                Some(Err(_)) => {
                    self.notify(user_id, crate::restore_recovery::PAUSE_TEXT)
                        .await;
                    return Ok(());
                }
                None => None,
            }
        } else {
            None
        };
        if participant.is_none() {
            // D-117: no participant timezone; Discord timestamps localise.
            let timezone = "UTC";
            // The name and the signup share one lock, so two joins without a
            // Discord name get different numbers.
            let db = self.lock();
            let display_name = display_name(&db, &event.id, author_name, participant.as_ref())?;
            signup(
                &db,
                &event.id,
                user_id,
                &display_name,
                timezone,
                max_handoffs,
                self.now(),
            )
            .map_err(|error| error.to_string())?;
            if let Some(contents) = late_read {
                crate::restore_recovery::apply_after_join(
                    &db,
                    &event.id,
                    user_id,
                    contents,
                    self.now(),
                )
                .map_err(|error| error.to_string())?;
            }
        }
        if event.state == swap_core::EventState::Draft {
            // Item 21: Round 1 has not started. The person is signed up and
            // hears in this chat when it starts; nothing asks for a seed yet.
            let open_schedule = settings.schedule_visibility.as_deref() == Some("Open");
            let queue = settings.mode == crate::settings::Mode::Queue;
            self.notify(user_id, &crate::copy::early_signup(open_schedule, queue))
                .await;
            return Ok(());
        }
        let max_mib = upload_limit_mib(upload_limit, &settings);
        // D-087: name the one format; otherwise a person does not need the
        // whole list to act. A refusal still names the expected format.
        let extensions = settings.track_extensions();
        let seed = match extensions.as_slice() {
            [only] => format!("one track you made (.{only}, up to {max_mib} MB)"),
            [] => format!("one track file (up to {max_mib} MB)"),
            _ => format!(
                "one track you made ({}, up to {max_mib} MB)",
                crate::copy::format_list(&extensions)
            ),
        };
        // The pack DM owns the one seed ask, so the join DM must not repeat it.
        // This keeps the pack and its ask ahead of any seed receipt.
        let pack_ask = self.enqueue_pack_after_join(&event.id, user_id, false, self.now())?;
        // The join DM names the seed deadline of the open seed round. The host
        // closes joining, so the DM does not promise a start time.
        let seed_due = {
            let db = self.lock();
            RoundRepo::get(db.conn(), &event.id, 1)
                .map_err(|error| error.to_string())?
                .filter(|round| round.status == RoundStatus::Open)
                .and_then(|round| round.deadline_at)
        };
        // One control, and no question (MSW-251). The person decides later,
        // from this DM or from /swap status. A strict event with a fixed cap
        // has nothing to change, so the control and the change sentence go.
        // A repeat join names the cap the person saved, not the event
        // maximum. A queue has no saved choice of its own: its cap follows
        // the tracks.
        let named_cap = if settings.mode == crate::settings::Mode::Queue {
            maximum
        } else {
            // A saved cap above the current plan is not a number the event
            // can use: the picker offers the maximum.
            Some(max_handoffs.min(maximum.unwrap_or(max_handoffs)))
        };
        // The range decides whether a change is possible, not the saved
        // value: a saved minimum still has every larger cap to pick.
        let can_change =
            picks && maximum.is_some_and(|cap| cap > crate::preferences::minimum_tracks(&settings));
        let buttons = if can_change {
            change_limit_button(&event.id, user_id)
        } else {
            Vec::new()
        };
        let queue_derived = settings.mode == crate::settings::Mode::Queue
            && settings.queue_claims_per_participant.is_none();
        let cap = match named_cap {
            Some(_) if queue_derived => {
                "How many tracks you claim follows the tracks in the queue.".to_string()
            }
            Some(cap) => crate::delivery::change_limit_line(cap, can_change, can_change),
            None => "The host can set a cap on the tracks you claim. Until then, it follows the tracks in the event.".to_string(),
        };
        let open_schedule = settings.schedule_visibility.as_deref() == Some("Open");
        // D-126: a paused signup judges the seed deadline at the pause start
        // and shows the deadline as it will stand when the event resumes.
        let clock = {
            let db = self.lock();
            self.judgement_clock(db.conn(), &event.id)?
        };
        let seed_due_passed = seed_due.is_some_and(|at| at < clock);
        let seed_due = seed_due.map(|at| at + (self.now() - clock));
        let content = crate::copy::join_invite_for(
            &seed,
            &cap,
            seed_due,
            pack_ask,
            open_schedule,
            seed_due_passed,
            settings.mode == crate::settings::Mode::Queue,
        );
        // D-126: a paused signup says that the clock waits.
        let raw_content = if event.state == swap_core::EventState::Paused {
            format!("{content} The swap is paused now. Deadlines wait.")
        } else {
            content
        };
        // D-126/R7: the join DM carries the only seed ask when the event has
        // no pack, plus the deadline and the drop rule. It goes through the
        // durable outbox under the interaction id, so a retry of this command
        // does not send it twice.
        let intent = format!("join-dm:{}:{}", event.id, interaction.id);
        self.notify_keyed(
            user_id,
            &raw_content,
            buttons,
            Some(&intent),
            // The join invite points at the seed ask (its own when there is
            // no pack, the pack's when there is), so the thread copy carries
            // the @mention line (D-122).
            true,
        )
        .await;
        Ok(())
    }

    async fn handle_claim(
        &self,
        interaction: &InteractionRef,
        event_id: &str,
        user_id: &str,
        assignment_id: Option<&str>,
    ) -> Result<(), String> {
        let assignment_id = match assignment_id.filter(|value| !value.is_empty()) {
            Some(value) => value.to_string(),
            None => {
                let open = [swap_core::AssignmentStatus::Offered];
                match self.open_turn(event_id, user_id, &open).await? {
                    Some(assignment) => assignment.id,
                    None => return Ok(()),
                }
            }
        };
        let db = self.db.clone();
        let store = self.store.clone();
        let event = event_id.to_string();
        let user = user_id.to_string();
        let now = self.now();
        let outcome = tokio::task::spawn_blocking(move || {
            let db = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            claim(&db, &store, &event, &assignment_id, &user, now)
        })
        .await
        .map_err(|error| error.to_string())?;
        match outcome {
            Ok(_) => {
                // The card can leave the offer only after the claim commits.
                self.answer(
                    interaction,
                    "Claimed. The card and file arrive here.",
                    Vec::new(),
                    Vec::new(),
                )
                .await;
                self.refresh_track_card(event_id, user_id).await;
                Ok(())
            }
            Err(error) if terminal_claim(&error) => {
                self.answer(interaction, &claim_message(&error), Vec::new(), Vec::new())
                    .await;
                Ok(())
            }
            Err(error) => Err(error.to_string()),
        }
    }

    async fn handle_extension(
        &self,
        event_id: &str,
        user_id: &str,
        hours: i64,
    ) -> Result<Option<crate::engine::ExtensionOutcome>, String> {
        let outcome = {
            let db = self.lock();
            // The button edits its own reminder message, so no extra DM.
            crate::engine::request_extension(&db, event_id, user_id, hours, self.now(), false)
        };
        match outcome {
            Ok(outcome) => Ok(Some(outcome)),
            Err(error) => {
                self.notify(user_id, &extension_message(&error)).await;
                Ok(None)
            }
        }
    }

    async fn handle_skip(
        &self,
        interaction: &InteractionRef,
        event_id: &str,
        user_id: &str,
        assignment_id: Option<&str>,
    ) -> Result<(), String> {
        let db = self.db.clone();
        let event = event_id.to_string();
        let user = user_id.to_string();
        let turn = assignment_id.map(str::to_string);
        let now = self.now();
        let outcome = tokio::task::spawn_blocking(move || {
            let db = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            crate::engine::skip_turn(&db, &event, &user, turn.as_deref(), now)
        })
        .await
        .map_err(|error| error.to_string())?;
        match outcome {
            Ok(_) => {
                self.answer(interaction, "Done.", Vec::new(), Vec::new())
                    .await;
                self.refresh_track_card(event_id, user_id).await;
                Ok(())
            }
            Err(error) => {
                eprintln!("skip refused: {error}");
                self.answer(
                    interaction,
                    "There is no open turn to skip. It may have ended already.",
                    Vec::new(),
                    Vec::new(),
                )
                .await;
                Ok(())
            }
        }
    }

    /// True when the turn that a card button names is still this person's open
    /// turn: the event matches, the person holds it, and it can be skipped.
    fn turn_is_open(
        &self,
        event_id: &str,
        user_id: &str,
        assignment_id: &str,
    ) -> Result<bool, String> {
        let db = self.lock();
        let turn =
            AssignmentRepo::get(db.conn(), assignment_id).map_err(|error| error.to_string())?;
        Ok(turn.is_some_and(|turn| {
            turn.event_id == event_id
                && turn.participant_id == user_id
                && matches!(
                    turn.status,
                    swap_core::AssignmentStatus::Offered
                        | swap_core::AssignmentStatus::Claimed
                        | swap_core::AssignmentStatus::Overdue
                )
        }))
    }

    /// A person who left asks the host to restore them (D-107). One press
    /// raises one host decision and one audit line. A second press changes
    /// nothing.
    async fn ask_restore(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
    ) -> Result<(), String> {
        let now = self.now();
        let result = {
            let db = self.lock();
            crate::leave::ask_restore(&db, event_id, user_id, now)
        };
        let content = match result {
            Ok(true) => crate::copy::restore_asked(),
            Ok(false) => {
                "You already asked the host. You get a message here when the host decides."
            }
            Err(EngineError::ParticipantLeft) => "You are back in this swap. Nothing changed.",
            Err(EngineError::ParticipantRemoved) => crate::leave::REMOVED_REPLY,
            Err(EngineError::ParticipantNotFound(_)) => {
                "You are not in this swap event. Nothing changed."
            }
            Err(error) => {
                eprintln!("restore ask failed: {error}");
                "The ask failed. Nothing changed. Try again or ask the host."
            }
        };
        self.answer(interaction, content, Vec::new(), Vec::new())
            .await;
        Ok(())
    }

    /// The clock that deadline judgement uses. A paused event judges every
    /// deadline at its pause start (D-126).
    fn judgement_clock(&self, conn: &swap_db::Connection, event_id: &str) -> Result<i64, String> {
        crate::engine::deadline_clock(conn, event_id, self.now()).map_err(|error| error.to_string())
    }

    /// The judgement clock and the pause shift that the displayed deadlines
    /// carry while the event is paused.
    fn judgement_time(&self, event_id: &str) -> Result<(i64, i64), String> {
        let db = self.lock();
        let clock = self.judgement_clock(db.conn(), event_id)?;
        Ok((clock, (self.now() - clock).max(0)))
    }

    /// True when the event is paused now, so a deadline-bearing answer names
    /// no absolute time (R10-1).
    fn event_is_paused(&self, event_id: &str) -> Result<bool, String> {
        let db = self.lock();
        Ok(EventRepo::get(db.conn(), event_id)
            .map_err(|error| error.to_string())?
            .is_some_and(|event| event.state == swap_core::EventState::Paused))
    }

    /// True when the offer that a button names is still open to this person:
    /// the event matches, the person owns it, it is still offered, and its
    /// claim deadline has not passed. An old button answers instead of
    /// failing. A paused event judges the claim at the pause start (D-126).
    fn offer_is_open(
        &self,
        event_id: &str,
        user_id: &str,
        assignment_id: &str,
    ) -> Result<bool, String> {
        let db = self.lock();
        let turn =
            AssignmentRepo::get(db.conn(), assignment_id).map_err(|error| error.to_string())?;
        let clock = self.judgement_clock(db.conn(), event_id)?;
        Ok(turn.is_some_and(|turn| {
            turn.event_id == event_id
                && turn.participant_id == user_id
                && turn.status == swap_core::AssignmentStatus::Offered
                && turn
                    .due_at
                    .is_some_and(|due| clock <= turn.claim_deadline_at.unwrap_or(due))
        }))
    }

    /// The open turn that a command without a track acts on. The database
    /// allows one per participant. Without one, the bot answers and the
    /// result is `None`.
    async fn open_turn(
        &self,
        event_id: &str,
        user_id: &str,
        statuses: &[swap_core::AssignmentStatus],
    ) -> Result<Option<swap_db::AssignmentRecord>, String> {
        let turn = {
            let db = self.lock();
            AssignmentRepo::list_for_event(db.conn(), event_id)
                .map_err(|error| error.to_string())?
                .into_iter()
                .find(|turn| turn.participant_id == user_id && statuses.contains(&turn.status))
        };
        if turn.is_none() {
            self.notify(user_id, NO_OPEN_OFFER).await;
        }
        Ok(turn)
    }

    fn event_settings(&self, event_id: &str) -> Result<EventSettings, String> {
        let db = self.lock();
        Ok(EventRepo::get(db.conn(), event_id)
            .map_err(|error| error.to_string())?
            .and_then(|event| serde_json::from_str(&event.settings_json).ok())
            .unwrap_or_default())
    }

    /// The value of a choice token when the presser owns it. Otherwise the
    /// bot answers and nothing changes.
    async fn owned_value<'a>(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        token: Option<&'a str>,
    ) -> Option<&'a str> {
        match token.and_then(split_owner) {
            Some((owner, value)) if owner == user_id => Some(value),
            Some(_) => {
                self.reply(interaction, NOT_YOURS, Vec::new()).await;
                None
            }
            None => {
                self.reply(interaction, CHOICE_FAILED, Vec::new()).await;
                None
            }
        }
    }

    /// The claim cap step. One validation path serves the buttons, the
    /// select, and the modal. A cap sets it. The same cap twice is one
    /// change. After the signups close nothing changes.
    async fn tracks_choice(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
        value: &str,
        chosen: Option<&str>,
    ) -> Result<(), String> {
        let open = {
            let db = self.lock();
            EventRepo::get(db.conn(), event_id)
                .map_err(|error| error.to_string())?
                .is_some_and(|event| {
                    matches!(
                        event.state,
                        swap_core::EventState::Draft | swap_core::EventState::Signup
                    ) || crate::engine::paused_signup_in(db.conn(), event_id, event.state)
                        .unwrap_or(false)
                })
        };
        let settings = self.event_settings(event_id)?;
        if !open {
            self.answer(
                interaction,
                &signups_closed(settings.mode == crate::settings::Mode::Queue),
                Vec::new(),
                Vec::new(),
            )
            .await;
            return Ok(());
        }
        let minimum = minimum_tracks(&settings);
        // The picker offers only caps that can fill the schedule. A cap above
        // the number of rounds edits nothing more.
        let maximum = maximum_tracks(&settings);
        let current = {
            let db = self.lock();
            ParticipantRepo::get(db.conn(), event_id, user_id)
                .map_err(|error| error.to_string())?
                .map(|participant| participant.max_handoffs)
                .unwrap_or(maximum)
        };
        let seed_in = self.seed_in(event_id, user_id);
        match value {
            "keep" => {
                // The button belongs to the join message, which stays as the
                // record. The answer is a new message.
                self.save_limit(interaction, user_id, event_id, maximum, false)
                    .await
            }
            "open" => {
                self.limit_picker_message(
                    interaction,
                    user_id,
                    event_id,
                    minimum,
                    maximum,
                    current,
                    seed_in,
                    None,
                )
                .await
            }
            "other" => {
                let Ok(custom_id) =
                    CustomId::new(event_id, Action::Tracks, Some(owned(user_id, "other")))
                else {
                    self.reply(interaction, CHOICE_FAILED, Vec::new()).await;
                    return Ok(());
                };
                self.discord
                    .show_modal(
                        interaction,
                        limit_modal(&custom_id.to_string(), minimum, maximum),
                    )
                    .await
                    .map_err(|error| error.to_string())
            }
            _ => {
                let raw = chosen
                    .or(Some(value).filter(|raw| !raw.is_empty()))
                    .unwrap_or("");
                match parse_limit(raw, minimum, maximum) {
                    Ok(count) => {
                        self.save_limit(interaction, user_id, event_id, count, true)
                            .await
                    }
                    Err(copy) => {
                        self.limit_picker_message(
                            interaction,
                            user_id,
                            event_id,
                            minimum,
                            maximum,
                            current,
                            seed_in,
                            Some(&copy),
                        )
                        .await
                    }
                }
            }
        }
    }

    /// The @mention line for an interaction that answers in a private
    /// fallback thread. A file ask in the thread always names the mention
    /// (D-122); a DM answer adds nothing.
    async fn thread_file_line_for(&self, interaction: &InteractionRef) -> Option<String> {
        let channel = interaction.channel_id()?;
        let in_thread = {
            let db = self.lock();
            FallbackThreadRepo::list_open(db.conn())
                .map(|rows| rows.iter().any(|row| row.thread_id == channel))
                .unwrap_or(false)
        };
        if !in_thread {
            return None;
        }
        let bot = self.discord.current_user_id().await.ok();
        Some(crate::copy::thread_file_line(
            bot.as_ref().map(|bot| bot.0.as_str()),
        ))
    }

    /// True when the person already sent a seed track.
    fn seed_in(&self, event_id: &str, user_id: &str) -> bool {
        let db = self.lock();
        TrackRepo::list_for_event(db.conn(), event_id)
            .map(|tracks| tracks.iter().any(|track| track.owner_id == user_id))
            .unwrap_or(false)
    }

    /// The file line beside a limit control: a seeded person reads that the
    /// next file replaces the seed, not a first ask.
    fn seed_line(seed_in: bool) -> &'static str {
        if seed_in {
            "Your seed is in. Send a new file only to replace it."
        } else {
            "Send one track file in this chat when you are ready."
        }
    }

    /// Show the claim cap picker and keep the seed instruction visible.
    #[allow(clippy::too_many_arguments)]
    async fn limit_picker_message(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
        minimum: u32,
        maximum: u32,
        current: u32,
        seed_in: bool,
        error: Option<&str>,
    ) -> Result<(), String> {
        let maximum = maximum.clamp(minimum, MAX_TRACKS);
        let (buttons, selects) = limit_picker(event_id, user_id, minimum, maximum);
        // A saved cap above the plan is not a number the picker offers.
        let current = current.min(maximum);
        let current_tracks = if current == 1 { "track" } else { "tracks" };
        let mut content = format!(
            "{}{} You now edit up to {current} {current_tracks}. How many tracks will you edit? Pick a number from {minimum} to {maximum}.",
            error.map(|copy| format!("{copy}\n\n")).unwrap_or_default(),
            Self::seed_line(seed_in)
        );
        if let Some(line) = self.thread_file_line_for(interaction).await {
            content.push('\n');
            content.push_str(&line);
        }
        // A new message leaves the join message as the record.
        self.new_message(interaction, &content, buttons, selects)
            .await;
        Ok(())
    }

    /// Store one claim cap and confirm it with "at most". The join message
    /// keeps its text; only a control on the picker message is edited.
    async fn save_limit(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
        count: u32,
        edit_picker: bool,
    ) -> Result<(), String> {
        let outcome = {
            let db = self.lock();
            set_participant_tracks(&db, event_id, user_id, count, self.now())
        };
        match outcome {
            Ok(count) => {
                let mut content = format!(
                    "{} {}",
                    limit_confirmation(count),
                    Self::seed_line(self.seed_in(event_id, user_id))
                );
                if let Some(line) = self.thread_file_line_for(interaction).await {
                    content.push('\n');
                    content.push_str(&line);
                }
                if edit_picker {
                    self.answer(interaction, &content, Vec::new(), Vec::new())
                        .await;
                } else {
                    self.new_message(interaction, &content, Vec::new(), Vec::new())
                        .await;
                }
            }
            Err(EngineError::WrongEventState { .. }) => {
                let queue = self
                    .event_settings(event_id)
                    .map(|settings| settings.mode == crate::settings::Mode::Queue)
                    .unwrap_or(false);
                self.reply(interaction, &signups_closed(queue), Vec::new())
                    .await
            }
            Err(error) => {
                eprintln!("claim cap failed: {error}");
                self.reply(interaction, CHOICE_FAILED, Vec::new()).await
            }
        }
        Ok(())
    }

    /// The Name the track button opens a modal with one field. D-125: a final
    /// editor can name or rename the track until the reveal.
    async fn title_button(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        custom_id: &CustomId,
    ) -> Result<(), String> {
        let Some((track_code, turn)) = custom_id
            .token()
            .and_then(|token| self.title_target(custom_id.event_id(), user_id, token))
        else {
            self.reply(
                interaction,
                "No track waits for a title from you. Press Name the track after you send your file.",
                Vec::new(),
            )
            .await;
            return Ok(());
        };
        let track_code = track_code.as_str();
        let (candidates, _) = {
            let db = self.lock();
            crate::engine::title_candidates(&db, custom_id.event_id(), user_id).unwrap_or_default()
        };
        if !candidates.iter().any(|code| code == track_code) {
            let (queue, final_editor) = {
                let db = self.lock();
                let queue = EventRepo::get(db.conn(), custom_id.event_id())
                    .ok()
                    .flatten()
                    .and_then(|event| {
                        serde_json::from_str::<EventSettings>(&event.settings_json).ok()
                    })
                    .is_some_and(|settings| settings.mode == crate::settings::Mode::Queue);
                let final_editor =
                    crate::engine::is_final_editor(&db, custom_id.event_id(), track_code, user_id)
                        .unwrap_or(false);
                (queue, final_editor)
            };
            let content = if self.titles_closed(custom_id.event_id()) {
                "Titles are closed for this event now."
            } else if queue && final_editor {
                crate::copy::QUEUE_TITLE_NOT_YET
            } else {
                let earlier = {
                    let db = self.lock();
                    crate::engine::holds_earlier_edit(
                        &db,
                        custom_id.event_id(),
                        track_code,
                        user_id,
                    )
                    .unwrap_or(false)
                };
                if earlier {
                    crate::copy::TITLE_NOT_YOU
                } else {
                    "No track waits for a title from you."
                }
            };
            self.reply(interaction, content, Vec::new()).await;
            return Ok(());
        }
        let current = {
            let db = self.lock();
            swap_db::TrackTitleRepo::get(db.conn(), custom_id.event_id(), track_code)
                .ok()
                .flatten()
                .map(|title| title.title)
        };
        let modal = title_modal(&custom_id.to_string(), turn, current.as_deref());
        if let Err(error) = self.discord.show_modal(interaction, modal).await {
            eprintln!("title modal failed: {error}");
        }
        Ok(())
    }

    /// The "Add a note" button opens a one-field form (D-117). The engine
    /// checks the turn and the person when the form comes back.
    async fn note_button(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        custom_id: &CustomId,
    ) -> Result<(), String> {
        // Idea 2: the form starts with the current note, so the person sees
        // it and an unchanged send keeps it.
        let current = match custom_id.token() {
            Some(assignment_id) => {
                let db = self.lock();
                crate::engine::turn_note(&db, custom_id.event_id(), user_id, assignment_id)
                    .map_err(|error| error.to_string())?
            }
            None => None,
        };
        let modal = swap_discord::ModalRequest {
            custom_id: custom_id.to_string(),
            title: "A note for the reveal".to_string(),
            field_id: NOTE_FIELD.to_string(),
            label: "Your note (leave it empty to remove it)".to_string(),
            max_length: crate::engine::NOTE_MAX_CHARS as u16,
            numeric: false,
            value: current,
            required: false,
        };
        if let Err(error) = self.discord.show_modal(interaction, modal).await {
            eprintln!("note modal failed: {error}");
        }
        Ok(())
    }

    /// The note form. An empty note clears it; a later form replaces it.
    async fn note_submit(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        custom_id: &CustomId,
        fields: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), String> {
        let Some(assignment_id) = custom_id.token() else {
            self.reply(interaction, CHOICE_FAILED, Vec::new()).await;
            return Ok(());
        };
        let body = fields.get(NOTE_FIELD).map(String::as_str).unwrap_or("");
        let outcome = {
            let db = self.lock();
            crate::engine::set_turn_note(
                &db,
                custom_id.event_id(),
                user_id,
                assignment_id,
                body,
                self.now(),
            )
        };
        let content = match outcome {
            Ok(Some(_)) => crate::copy::NOTE_SAVED,
            Ok(None) => crate::copy::NOTE_CLEARED,
            Err(EngineError::NoteTooLong) => crate::copy::NOTE_TOO_LONG,
            Err(EngineError::WrongEventState { .. }) => crate::copy::NOTE_CLOSED,
            Err(_) => CHOICE_FAILED,
        };
        self.reply(interaction, content, Vec::new()).await;
        Ok(())
    }

    /// The title modal submit. A second submit changes nothing.
    async fn title_submit(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        custom_id: &CustomId,
        fields: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), String> {
        let (Some((track_code, turn)), Some(title)) = (
            custom_id
                .token()
                .and_then(|token| self.title_target(custom_id.event_id(), user_id, token)),
            fields.get(TITLE_FIELD),
        ) else {
            self.reply(interaction, CHOICE_FAILED, Vec::new()).await;
            return Ok(());
        };
        let track_code = track_code.as_str();
        let outcome = {
            let db = self.lock();
            crate::engine::set_track_title_for_user_on_track(
                &db,
                custom_id.event_id(),
                user_id,
                Some(track_code),
                title,
                self.now(),
            )
        };
        let saved = outcome.is_ok();
        let content = match outcome {
            Ok(record) => format!(
                "Saved. {} is called {} at the reveal.",
                turn.your_start(),
                record.title
            ),
            Err(error) => title_message(&error),
        };
        self.reply(interaction, &content, Vec::new()).await;
        if saved {
            self.refresh_track_card(custom_id.event_id(), user_id).await;
        }
        Ok(())
    }

    /// The classic rounds whose planned turns a pause gives up: the plan
    /// cells of this person in rounds that have not opened. The queue has no
    /// plan, so the list is empty there.
    fn given_up_rounds(&self, event_id: &str, user_id: &str) -> Vec<u32> {
        let db = self.lock();
        crate::engine::participant_schedule(&db, event_id, user_id, self.now())
            .map(|view| {
                let view = view.into_inner();
                view.future.iter().map(|turn| turn.round_no).collect()
            })
            .unwrap_or_default()
    }

    /// How a message names one turn for its holder (D-113).
    fn turn_of(&self, assignment: &swap_db::AssignmentRecord) -> crate::copy::TurnName {
        let db = self.lock();
        crate::copy::turn_name(db.conn(), assignment)
    }

    /// The track and turn that a title token names. A new token is the
    /// person's own turn; an older token is a track code.
    fn title_target(
        &self,
        event_id: &str,
        user_id: &str,
        token: &str,
    ) -> Option<(String, crate::copy::TurnName)> {
        let db = self.lock();
        let turns = AssignmentRepo::list_for_event(db.conn(), event_id).ok()?;
        let own = |turn: &&swap_db::AssignmentRecord| turn.participant_id == user_id;
        let turn = turns
            .iter()
            .filter(own)
            .find(|turn| turn.id == token)
            .or_else(|| {
                turns
                    .iter()
                    .filter(own)
                    .filter(|turn| turn.track_code == token)
                    .max_by_key(|turn| turn.round)
            })?;
        Some((
            turn.track_code.clone(),
            crate::copy::turn_name(db.conn(), turn),
        ))
    }

    /// The title tokens and names of the tracks that wait for this person.
    fn title_turns(
        &self,
        event_id: &str,
        user_id: &str,
        codes: &[String],
    ) -> Vec<(String, crate::copy::TurnName)> {
        let db = self.lock();
        let turns = AssignmentRepo::list_for_event(db.conn(), event_id).unwrap_or_default();
        codes
            .iter()
            .filter_map(|code| {
                turns
                    .iter()
                    .filter(|turn| {
                        turn.participant_id == user_id
                            && &turn.track_code == code
                            && turn.status == swap_core::AssignmentStatus::Submitted
                    })
                    .max_by_key(|turn| turn.round)
                    .map(|turn| (turn.id.clone(), crate::copy::turn_name(db.conn(), turn)))
            })
            .collect()
    }

    /// The turn that an extension token names, if it is still current.
    fn extendable_turn(
        &self,
        event_id: &str,
        user_id: &str,
        assignment_id: &str,
        due_at: i64,
    ) -> Result<Option<swap_db::AssignmentRecord>, String> {
        let db = self.lock();
        Ok(AssignmentRepo::get(db.conn(), assignment_id)
            .map_err(|error| error.to_string())?
            .filter(|turn| {
                turn.participant_id == user_id
                    && turn.event_id == event_id
                    && turn.due_at == Some(due_at)
                    && matches!(
                        turn.status,
                        swap_core::AssignmentStatus::Claimed | swap_core::AssignmentStatus::Overdue
                    )
            }))
    }

    /// True when the token names the person's live turn but an earlier
    /// deadline. The host extended the turn after the button was sent.
    fn extend_token_is_stale(
        &self,
        event_id: &str,
        user_id: &str,
        assignment_id: &str,
        due_at: i64,
    ) -> Result<bool, String> {
        let db = self.lock();
        Ok(AssignmentRepo::get(db.conn(), assignment_id)
            .map_err(|error| error.to_string())?
            .is_some_and(|turn| {
                turn.participant_id == user_id
                    && turn.event_id == event_id
                    && turn.due_at != Some(due_at)
                    && matches!(
                        turn.status,
                        swap_core::AssignmentStatus::Claimed | swap_core::AssignmentStatus::Overdue
                    )
            }))
    }

    /// The Extend button asks first. The confirmation is the one decision.
    async fn extend_ask(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
        token: Option<&str>,
    ) -> Result<(), String> {
        let Some((assignment_id, due_at)) = token.and_then(parse_extend_ask_token) else {
            self.reply(interaction, OLD_OFFER, Vec::new()).await;
            return Ok(());
        };
        let Some(turn) = self.extendable_turn(event_id, user_id, assignment_id, due_at)? else {
            let text = if self.extend_token_is_stale(event_id, user_id, assignment_id, due_at)? {
                // The card carries the same old token, so replace it before
                // the person presses it again.
                self.refresh_track_card(event_id, user_id).await;
                STALE_EXTEND
            } else {
                OLD_OFFER
            };
            self.reply(interaction, text, Vec::new()).await;
            return Ok(());
        };
        if self.extensions_left(&turn.id)? <= 0 {
            let (clock, _) = self.judgement_time(event_id)?;
            self.reply(
                interaction,
                &crate::copy::no_more_extensions(
                    self.turn_of(&turn),
                    due_at,
                    self.now(),
                    clock,
                    self.event_is_paused(event_id)?,
                ),
                Vec::new(),
            )
            .await;
            return Ok(());
        }
        let mut buttons = Vec::new();
        if let Ok(confirm) = CustomId::new(
            event_id,
            Action::ExtendConfirm,
            Some(format!("{assignment_id}-{due_at}")),
        ) {
            buttons.push(Button {
                custom_id: confirm.to_string(),
                label: "Confirm".to_string(),
                style: ButtonStyle::Primary,
            });
        }
        if let Ok(cancel) = CustomId::new(event_id, Action::ExtendCancel, None) {
            buttons.push(Button {
                custom_id: cancel.to_string(),
                label: "Cancel".to_string(),
                style: ButtonStyle::Secondary,
            });
        }
        // Under the opt-in policy the first 6 hours of a claimed turn are
        // approved at once, so the ask does not send the person to the host.
        let left = self.extensions_left(&turn.id)?;
        let request_open = {
            let db = self.lock();
            swap_db::HostDecisionRepo::open_for_assignment(db.conn(), &turn.id, "extension")
                .ok()
                .flatten()
                .is_some()
        };
        let auto_first = self.event_settings(event_id).is_ok_and(|settings| {
            settings.extension_policy == crate::settings::ExtensionPolicy::AutoFirstSixHours
        });
        let approved_at_once = auto_first
            && turn.status == swap_core::AssignmentStatus::Claimed
            && left == crate::engine::MAX_EXTENSIONS
            && !request_open;
        self.reply(
            interaction,
            &crate::copy::extension_ask(self.turn_of(&turn), left, approved_at_once),
            buttons,
        )
        .await;
        Ok(())
    }

    /// Confirm sends the request that the command sends, and the host hears
    /// about it.
    async fn extend_confirm(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
        token: Option<&str>,
    ) -> Result<(), String> {
        let Some((assignment_id, due_at)) = token.and_then(parse_extend_ask_token) else {
            self.reply(interaction, OLD_OFFER, Vec::new()).await;
            return Ok(());
        };
        let Some(turn) = self.extendable_turn(event_id, user_id, assignment_id, due_at)? else {
            let text = if self.extend_token_is_stale(event_id, user_id, assignment_id, due_at)? {
                // The card carries the same old token, so replace it before
                // the person presses it again.
                self.refresh_track_card(event_id, user_id).await;
                STALE_EXTEND
            } else {
                OLD_OFFER
            };
            self.reply(interaction, text, Vec::new()).await;
            return Ok(());
        };
        let outcome = {
            let db = self.lock();
            crate::engine::request_extension(&db, event_id, user_id, 6, self.now(), false)
        };
        let (clock, shift) = self.judgement_time(event_id)?;
        let paused = self.event_is_paused(event_id)?;
        let content = match outcome {
            Ok(outcome) => match outcome.status {
                crate::engine::ExtensionStatus::Approved => {
                    let due = outcome.due_at.unwrap_or(due_at);
                    let left = self.extensions_left(&turn.id)?;
                    if paused {
                        format!(
                            "{}: 6 more hours. The event is paused, so the deadline moves with the resume. {}",
                            self.turn_of(&turn).your_start(),
                            crate::copy::extension_budget(left)
                        )
                    } else {
                        format!(
                            "{}: 6 more hours. Due <t:{}:f>. {}",
                            self.turn_of(&turn).your_start(),
                            due + shift,
                            crate::copy::extension_budget(left)
                        )
                    }
                }
                crate::engine::ExtensionStatus::PendingHost => {
                    let due = outcome.due_at.unwrap_or(due_at);
                    let asked = if paused {
                        "Your request for 6 more hours went to the host. The event is paused, so the deadline moves with the resume. The host will answer.".to_string()
                    } else if due > clock {
                        // S6: a deadline that already passed does not "stay".
                        format!(
                            "Your request for 6 more hours went to the host. Your deadline stays <t:{}:f> until they answer.",
                            due + shift
                        )
                    } else {
                        "Your request for 6 more hours went to the host. Send your file here as soon as you can.".to_string()
                    };
                    format!("{asked}{}", self.pending_skip_line(event_id, due))
                }
                crate::engine::ExtensionStatus::Refused => crate::copy::no_more_extensions(
                    self.turn_of(&turn),
                    outcome.due_at.unwrap_or(due_at),
                    self.now(),
                    clock,
                    self.event_is_paused(event_id)?,
                ),
            },
            Err(error) => extension_message(&error),
        };
        let content = match self.thread_file_line_for(interaction).await {
            Some(line) => format!("{content}\n{line}"),
            None => content,
        };
        self.answer(interaction, &content, Vec::new(), Vec::new())
            .await;
        self.refresh_track_card(event_id, user_id).await;
        Ok(())
    }

    /// R3 S6: with auto-skip on, a pending request does not stop the skip.
    /// The answer names the skip time, or nothing while the event is paused
    /// (no skip can run) or when auto-skip is off.
    fn pending_skip_line(&self, event_id: &str, due_at: i64) -> String {
        let at = {
            let db = self.lock();
            let paused = EventRepo::get(db.conn(), event_id)
                .ok()
                .flatten()
                .is_some_and(|event| event.state == swap_core::EventState::Paused);
            if paused {
                None
            } else {
                crate::engine::auto_skip_at(&db, event_id, due_at)
                    .ok()
                    .flatten()
            }
        };
        at.map(crate::copy::pending_extension_skip)
            .unwrap_or_default()
    }

    /// Pause or resume offers from the track card.
    async fn pause_button(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
        pause: bool,
    ) -> Result<(), String> {
        // The label on the button is the intent. Reading the live readiness
        // made a stale card do the opposite of its label.
        let result = {
            let db = self.lock();
            set_participant_ready(&db, event_id, user_id, !pause, self.now())
        };
        match result {
            Ok(()) => {
                let content = if !pause {
                    "You're back. Your next offer arrives here if there is one.".to_string()
                } else {
                    crate::copy::paused_text(&self.given_up_rounds(event_id, user_id))
                };
                self.answer(interaction, &content, Vec::new(), Vec::new())
                    .await;
                self.refresh_track_card(event_id, user_id).await;
                Ok(())
            }
            Err(error) => {
                let content = match error {
                    EngineError::EventNotFound(_) | EngineError::WrongEventState { .. } => {
                        crate::copy::PAUSE_NOT_RUNNING
                    }
                    EngineError::ParticipantNotFound(_) => crate::copy::PAUSE_NOT_IN,
                    _ => crate::copy::PAUSE_FAILED,
                };
                self.reply(interaction, content, Vec::new()).await;
                Ok(())
            }
        }
    }

    /// S7: "Pause offers" asks once and names the turns that the person
    /// gives up. Nothing changes until they press Pause.
    async fn pause_ask(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
    ) -> Result<(), String> {
        let content = crate::copy::pause_confirm(&self.given_up_rounds(event_id, user_id));
        let buttons = [
            (Action::PauseConfirm, "Pause offers", ButtonStyle::Danger),
            (
                Action::SkipCancel,
                "Keep offers coming",
                ButtonStyle::Secondary,
            ),
        ]
        .into_iter()
        .filter_map(|(action, label, style)| {
            let custom_id = CustomId::new(event_id, action, None).ok()?;
            Some(Button {
                custom_id: custom_id.to_string(),
                label: label.to_string(),
                style,
            })
        })
        .collect();
        self.reply(interaction, &content, buttons).await;
        Ok(())
    }

    /// An extension button. The token binds it to one turn and its deadline,
    /// so a second press after the change does nothing.
    async fn extend_button(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
        token: Option<&str>,
    ) -> Result<(), String> {
        let Some((hours, assignment_id, due_at)) = token.and_then(parse_extend_token) else {
            let (clock, _) = self.judgement_time(event_id)?;
            // An older button names no hours. Ask instead of guessing, unless
            // the budget is used up.
            let (content, buttons) = match self.held_turn(event_id, user_id)? {
                Some((turn, due)) if self.extensions_left(&turn.id)? <= 0 => (
                    crate::copy::no_more_extensions(
                        self.turn_of(&turn),
                        due,
                        self.now(),
                        clock,
                        self.event_is_paused(event_id)?,
                    ),
                    Vec::new(),
                ),
                Some((turn, due)) => (
                    format!(
                        "Ask for more time on {}. {}",
                        self.turn_of(&turn).your(),
                        crate::copy::extension_budget(self.extensions_left(&turn.id)?)
                    ),
                    extend_ask_buttons(event_id, &turn.id, due),
                ),
                None => (NO_CLAIMED_TRACK.to_string(), Vec::new()),
            };
            self.answer(interaction, &content, buttons, Vec::new())
                .await;
            return Ok(());
        };
        let turn = {
            let db = self.lock();
            AssignmentRepo::get(db.conn(), assignment_id).map_err(|error| error.to_string())?
        };
        let current = turn.as_ref().is_some_and(|turn| {
            turn.participant_id == user_id
                && turn.event_id == event_id
                && turn.due_at == Some(due_at)
                && matches!(
                    turn.status,
                    swap_core::AssignmentStatus::Claimed | swap_core::AssignmentStatus::Overdue
                )
        });
        if !current {
            self.reply(
                interaction,
                "Nothing changed. This button is for an earlier deadline. Press Extend on your track card to see the current one.",
                Vec::new(),
            )
            .await;
            return Ok(());
        }
        let Some(turn) = turn else {
            return Ok(());
        };
        let track = self.turn_of(&turn);
        let unit = if hours == 1 { "hour" } else { "hours" };
        let (clock, shift) = self.judgement_time(event_id)?;
        let paused = self.event_is_paused(event_id)?;
        let content = match self.handle_extension(event_id, user_id, hours).await? {
            Some(outcome) => match outcome.status {
                crate::engine::ExtensionStatus::Approved => {
                    let due = outcome.due_at.unwrap_or(due_at);
                    let left = self.extensions_left(assignment_id)?;
                    if paused {
                        format!(
                            "{}: {hours} more {unit}. The event is paused, so the deadline moves with the resume. {}",
                            track.your_start(),
                            crate::copy::extension_budget(left)
                        )
                    } else {
                        format!(
                            "{}: {hours} more {unit}. Due <t:{}:f>. {}",
                            track.your_start(),
                            due + shift,
                            crate::copy::extension_budget(left)
                        )
                    }
                }
                crate::engine::ExtensionStatus::PendingHost => {
                    let due = outcome.due_at.unwrap_or(due_at);
                    let asked = if paused {
                        format!(
                            "Your request for {hours} more {unit} went to the host. The event is paused, so the deadline moves with the resume. The host will answer."
                        )
                    } else if due > clock {
                        format!(
                            "Your request for {hours} more {unit} went to the host. Your deadline stays <t:{}:f> until they answer.",
                            due + shift
                        )
                    } else {
                        format!(
                            "Your request for {hours} more {unit} went to the host. Send your file as soon as you can."
                        )
                    };
                    format!("{asked}{}", self.pending_skip_line(event_id, due))
                }
                crate::engine::ExtensionStatus::Refused => crate::copy::no_more_extensions(
                    track,
                    outcome.due_at.unwrap_or(due_at),
                    self.now(),
                    clock,
                    self.event_is_paused(event_id)?,
                ),
            },
            None => OLD_OFFER.to_string(),
        };
        // Edit the reminder that carries the button, not a new message.
        self.answer(interaction, &content, Vec::new(), Vec::new())
            .await;
        self.refresh_track_card(event_id, user_id).await;
        Ok(())
    }

    /// True after the reveal: a title can no longer change.
    fn titles_closed(&self, event_id: &str) -> bool {
        let db = self.lock();
        EventRepo::get(db.conn(), event_id)
            .ok()
            .flatten()
            .is_some_and(|event| {
                matches!(
                    event.state,
                    swap_core::EventState::Reveal | swap_core::EventState::Archived
                )
            })
    }

    /// The extensions that one turn still allows.
    fn extensions_left(&self, assignment_id: &str) -> Result<i64, String> {
        let db = self.lock();
        Ok(DeadlineRepo::get(db.conn(), assignment_id)
            .map_err(|error| error.to_string())?
            .map(|deadline| crate::engine::MAX_EXTENSIONS - deadline.extension_count)
            .unwrap_or(crate::engine::MAX_EXTENSIONS))
    }

    /// The claimed or overdue turn of a participant and its deadline.
    fn held_turn(
        &self,
        event_id: &str,
        user_id: &str,
    ) -> Result<Option<(swap_db::AssignmentRecord, i64)>, String> {
        let held = [
            swap_core::AssignmentStatus::Claimed,
            swap_core::AssignmentStatus::Overdue,
        ];
        let db = self.lock();
        Ok(AssignmentRepo::list_for_event(db.conn(), event_id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|turn| turn.participant_id == user_id && held.contains(&turn.status))
            .and_then(|turn| turn.due_at.map(|due| (turn, due))))
    }

    /// `/swap extend`: the extension buttons for the held track.
    async fn extend_command(&self, event_id: &str, user_id: &str) -> Result<(), String> {
        let (clock, _) = self.judgement_time(event_id)?;
        match self.held_turn(event_id, user_id)? {
            Some((turn, due)) if self.extensions_left(&turn.id)? <= 0 => {
                self.notify(
                    user_id,
                    &crate::copy::no_more_extensions(
                        self.turn_of(&turn),
                        due,
                        self.now(),
                        clock,
                        self.event_is_paused(event_id)?,
                    ),
                )
                .await
            }
            Some((turn, due)) => {
                self.notify_with(
                    user_id,
                    &format!(
                        "Ask for more time on {}. {}",
                        self.turn_of(&turn).your(),
                        crate::copy::extension_budget(self.extensions_left(&turn.id)?)
                    ),
                    extend_ask_buttons(event_id, &turn.id, due),
                )
                .await
            }
            None => self.notify(user_id, NO_CLAIMED_TRACK).await,
        }
        Ok(())
    }

    /// `/swap title`: one Name button per track that this person can name.
    /// D-125: a final editor can also rename a track until the reveal, so the
    /// command reads the candidates, titled or not.
    async fn title_command(&self, event_id: &str, user_id: &str) -> Result<(), String> {
        let candidates = {
            let db = self.lock();
            crate::engine::title_candidates(&db, event_id, user_id)
        };
        match candidates {
            Ok((codes, _)) if !codes.is_empty() => {
                let turns = self.title_turns(event_id, user_id, &codes);
                let content = match turns.as_slice() {
                    [(_, turn)] => format!("You can name or rename {}.", turn.your()),
                    _ => "You can name or rename these tracks. Pick one.".to_string(),
                };
                self.notify_with(user_id, &content, title_buttons(event_id, &turns))
                    .await
            }
            Ok(_) => {
                let queue_waiting = {
                    let db = self.lock();
                    EventRepo::get(db.conn(), event_id)
                        .ok()
                        .flatten()
                        .and_then(|event| crate::engine::parse_settings(&event).ok())
                        .is_some_and(|settings| settings.mode == crate::settings::Mode::Queue)
                        && crate::engine::titles_waiting_in(db.conn(), event_id, user_id)
                            .map(|(_, holds_final)| holds_final)
                            .unwrap_or(false)
                };
                if self.titles_closed(event_id) {
                    self.notify(user_id, "Titles are closed for this event now.")
                        .await;
                } else if queue_waiting {
                    self.notify(user_id, crate::copy::QUEUE_TITLE_NOT_YET).await;
                } else {
                    self.notify(user_id, "No track is yours to name.").await;
                }
            }
            Err(error) => self.notify(user_id, &title_message(&error)).await,
        }
        Ok(())
    }

    /// Edit the card of the turn that the person holds. A card for a new
    /// turn goes through the durable outbox (M1): the worker retires the older
    /// card once and records the new message.
    pub async fn refresh_track_card(&self, event_id: &str, user_id: &str) {
        let key = crate::delivery::track_card_meta_key(event_id, user_id);
        let (state, previous) = {
            let db = self.lock();
            (
                crate::delivery::track_card_state(db.conn(), event_id, user_id),
                MetaRepo::get(db.conn(), &key).ok().flatten(),
            )
        };
        let card = match state {
            Ok(Some(card)) => card,
            Ok(None) => return,
            Err(error) => {
                eprintln!("track card state failed: {error}");
                return;
            }
        };
        // A stored card of the same turn (or an older value with no turn) is
        // edited in place. A deleted card is replaced through the outbox.
        if let Some(stored) = previous {
            let (turn, reference) = crate::delivery::card_meta(&stored);
            if turn.is_none_or(|turn| turn == card.assignment_id) && !reference.is_empty() {
                let thread = reference.split_once('|');
                // D-122: an edit in the private thread must still tell the
                // person to mention the bot with the file.
                let content = if thread.is_some() {
                    let bot = self.discord.current_user_id().await.ok();
                    let line =
                        crate::copy::thread_file_line(bot.as_ref().map(|bot| bot.0.as_str()));
                    format!("{}\n{line}", card.content)
                } else {
                    card.content.clone()
                };
                let message = OutboundMessage {
                    selects: Vec::new(),
                    nonce: None,
                    content,
                    buttons: card.buttons.clone(),
                };
                let edited = match thread {
                    Some((thread, message_id)) => {
                        self.discord
                            .edit_channel_message(
                                &DiscordChannelId::new(thread.to_string()),
                                &MessageId::new(message_id.to_string()),
                                message,
                            )
                            .await
                    }
                    None => {
                        self.discord
                            .edit_dm(
                                &DiscordUserId::new(user_id),
                                &MessageId::new(reference.to_string()),
                                message,
                            )
                            .await
                    }
                };
                if edited.is_ok() {
                    return;
                }
                {
                    let db = self.lock();
                    let _ = MetaRepo::remove(db.conn(), &key);
                }
                // The card is gone: send it again through the outbox. A new
                // intent keeps the deleted card's old row from swallowing the
                // resend. The worker owns the fallback thread and its
                // @mention line.
                let queued = {
                    let db = self.lock();
                    let delivery = PendingDelivery::TurnCard {
                        user_id: user_id.to_string(),
                        event_id: event_id.to_string(),
                        assignment_id: card.assignment_id.clone(),
                        content: card.content.clone(),
                        buttons: card.buttons.clone(),
                    };
                    let intent = format!(
                        "track_card_resend:{event_id}:{user_id}:{}",
                        crate::ids::random_hex_128().unwrap_or_default()
                    );
                    crate::delivery::enqueue_pending_once(
                        db.conn(),
                        event_id,
                        &delivery,
                        &intent,
                        self.now(),
                    )
                };
                match queued {
                    Ok(true) => self.wake.notify_one(),
                    Ok(false) => {}
                    Err(error) => eprintln!("track card resend enqueue failed: {error}"),
                }
                return;
            }
        }
        let queued = {
            let db = self.lock();
            crate::delivery::enqueue_turn_card(db.conn(), event_id, user_id, self.now())
        };
        match queued {
            Ok(true) => self.wake.notify_one(),
            Ok(false) => {}
            Err(error) => eprintln!("track card enqueue failed: {error}"),
        }
    }

    /// Toggle the Step in opt-in (D-123), refresh the card label, and return
    /// the answer. The button names its event; the command uses the person's
    /// open event.
    async fn step_in(&self, user_id: &str, event_id: Option<&str>) -> Result<String, String> {
        let event_id = match event_id {
            Some(event_id) => Some(event_id.to_string()),
            None => {
                let db = self.lock();
                EventRepo::open_for_user(db.conn(), user_id)
                    .map_err(|error| error.to_string())?
                    .map(|event| event.id)
            }
        };
        let Some(event_id) = event_id else {
            return Ok(STEP_IN_NO_EVENT.to_string());
        };
        let queue = {
            let db = self.lock();
            EventRepo::get(db.conn(), &event_id)
                .ok()
                .flatten()
                .and_then(|event| crate::engine::parse_settings(&event).ok())
                .is_some_and(|settings| settings.mode == crate::settings::Mode::Queue)
        };
        if queue {
            return Ok(
                "Step in is for rounds mode. A queue offers each track to whoever can take it."
                    .to_string(),
            );
        }
        let result = {
            let db = self.lock();
            crate::fill_in::toggle_step_in(&db, &event_id, user_id, self.now())
        };
        match result {
            Ok(on) => {
                self.refresh_track_card(&event_id, user_id).await;
                Ok(if on { STEP_IN_ON } else { STEP_IN_OFF }.to_string())
            }
            Err(EngineError::ParticipantNotFound(_)) => Ok(STEP_IN_NO_EVENT.to_string()),
            Err(error) => Err(error.to_string()),
        }
    }

    async fn active_event(&self, user_id: &str) -> Result<Option<String>, String> {
        let db = self.lock();
        Ok(EventRepo::active_for_user(db.conn(), user_id)
            .map_err(|error| error.to_string())?
            .map(|event| event.id))
    }

    /// `/swap status`: the turns the participant holds, the due times, and
    /// the open schedule when the host made it visible. Every call sends a
    /// new DM and retires the one before (R3 S2).
    async fn handle_status(&self, user_id: &str) -> Result<(), String> {
        let event = {
            let db = self.lock();
            EventRepo::open_for_user(db.conn(), user_id).map_err(|error| error.to_string())?
        };
        let Some(event) = event else {
            // A late seed waits for the host before the person has a
            // participant row, so the open-event lookup misses them.
            let pending = {
                let db = self.lock();
                swap_db::LateSeedRepo::pending_for_user(db.conn(), user_id)
                    .map_err(|error| error.to_string())?
            };
            if pending.is_some() {
                self.notify(
                    user_id,
                    "Your seed is held for host approval. You get a message here when the host decides.",
                )
                .await;
            } else {
                let revealed = {
                    let db = self.lock();
                    EventRepo::revealed_for_user(db.conn(), user_id)
                        .map_err(|error| error.to_string())?
                };
                if revealed.is_empty() {
                    self.notify(
                        user_id,
                        "There is no open swap event for you. Run /swap join in the event server, or ask the host to add you.",
                    )
                    .await;
                } else {
                    // The event ended: the join step cannot help, and the
                    // reveal message already holds the credits.
                    self.notify(
                        user_id,
                        "This swap is over. Your reveal message has your credits.",
                    )
                    .await;
                }
            }
            return Ok(());
        };
        let view = {
            let db = self.lock();
            participant_schedule(&db, &event.id, user_id, self.clock.now())
                .map_err(|error| error.to_string())?
        };
        let settings: EventSettings =
            serde_json::from_str(&event.settings_json).unwrap_or_default();
        let (limit, fill_in) = {
            let db = self.lock();
            let participant = ParticipantRepo::get(db.conn(), &event.id, user_id)
                .map_err(|error| error.to_string())?;
            let stored = participant
                .as_ref()
                .map(|person| person.max_handoffs)
                .unwrap_or_else(|| crate::preferences::maximum_tracks(&settings));
            let fill_in = participant
                .as_ref()
                .is_some_and(|person| person.role == swap_core::Role::FillIn);
            // The queue cap follows the tracks that arrived, so read the same
            // number the queue gates on, not the join-time estimate. A fill-in
            // is outside the plan and keeps the cap the host gave.
            let limit = if settings.mode == crate::settings::Mode::Queue {
                let tracks = TrackRepo::list_for_event(db.conn(), &event.id)
                    .map_err(|error| error.to_string())?
                    .len();
                crate::preferences::queue_claim_cap(&settings, tracks).unwrap_or(stored)
            } else if fill_in {
                stored
            } else {
                stored.min(crate::preferences::maximum_tracks(&settings))
            };
            (limit, fill_in)
        };
        // The seed phase has no plan. The one screen a person can ask must
        // still say whether their seed is in and when it is due (MSW-299).
        // After the seed round closes, the seed line stays through schedule
        // review: the person must not read as a stranger.
        let owned = {
            let db = self.lock();
            TrackRepo::list_for_event(db.conn(), &event.id)
                .map_err(|error| error.to_string())?
                .into_iter()
                .find(|track| track.owner_id == user_id)
        };
        let seed_open = {
            let db = self.lock();
            RoundRepo::get(db.conn(), &event.id, 1)
                .map_err(|error| error.to_string())?
                .is_some_and(|round| round.status == RoundStatus::Open)
        };
        let has_seed = owned.is_some();
        // D-126: the status judges and shows every deadline on the paused
        // clock, so a paused event never reads as past due.
        let clock = {
            let db = self.lock();
            self.judgement_clock(db.conn(), &event.id)?
        };
        let shift = self.now() - clock;
        let seed_line = if matches!(
            event.state,
            swap_core::EventState::Signup | swap_core::EventState::Paused
        ) && seed_open
        {
            Some(match owned {
                Some(_) => {
                    // The replace window is the one deadline a seeded person
                    // still has, so status names it.
                    let deadline = {
                        let db = self.lock();
                        RoundRepo::get(db.conn(), &event.id, 1)
                            .map_err(|error| error.to_string())?
                            .and_then(|round| round.deadline_at)
                    };
                    let replace = deadline
                        .filter(|at| *at > clock)
                        .map(|at| format!(" A new file before <t:{}:f> replaces it.", at + shift))
                        .unwrap_or_default();
                    format!("Your seed is in.{replace} ")
                }
                // A fill-in has no seed to send: the host brings the work.
                None if fill_in => {
                    "The host sends you a track when one needs an editor. ".to_string()
                }
                None if {
                    let db = self.lock();
                    swap_db::LateSeedRepo::pending_for_user(db.conn(), user_id)
                        .unwrap_or(None)
                        .is_some()
                } =>
                {
                    "Your seed waits for the host. ".to_string()
                }
                None => {
                    let deadline = {
                        let db = self.lock();
                        RoundRepo::get(db.conn(), &event.id, 1)
                            .map_err(|error| error.to_string())?
                            .and_then(|round| round.deadline_at)
                    };
                    match deadline {
                        // R3 S7: the D-116 name of the deadline.
                        Some(at) if at <= clock => format!(
                            "The {} passed. A seed you send now waits for the host. ",
                            crate::copy::first_deadline(
                                settings.mode == crate::settings::Mode::Queue
                            )
                        ),
                        Some(at) => {
                            format!(
                                "Send one track file in this chat before <t:{}:f>. ",
                                at + shift
                            )
                        }
                        None => "Send one track file in this chat. ".to_string(),
                    }
                }
            })
        } else if matches!(
            event.state,
            swap_core::EventState::Signup | swap_core::EventState::ScheduleReview
        ) {
            owned.map(|_| "Your seed is in. ".to_string())
        } else {
            None
        };
        let asks_file = seed_line.is_some() && !has_seed;
        let content = format!(
            "{}{}",
            seed_line.unwrap_or_default(),
            status_text(
                &view,
                event.state,
                seed_open,
                settings.mode == crate::settings::Mode::Queue,
                if settings.mode == crate::settings::Mode::Queue {
                    let db = self.lock();
                    crate::engine::queue_phase_in(db.conn(), &event.id, event.state, self.now())
                        .ok()
                } else {
                    None
                },
                shift,
                limit,
                settings.queue_claims_per_participant.is_some(),
            )
        );
        let buttons = status_buttons(
            &event.id,
            user_id,
            event.state,
            &settings,
            view.readiness == swap_core::Readiness::Paused,
        );
        let key = format!("participant.status.{user_id}");
        let previous = {
            let db = self.lock();
            MetaRepo::get(db.conn(), &key).map_err(|error| error.to_string())?
        };
        let message = OutboundMessage {
            selects: Vec::new(),
            nonce: None,
            content: crate::copy::name_event(&event.name, &content),
            buttons: buttons.clone(),
        };
        match self
            .discord
            .send_dm(&DiscordUserId::new(user_id), message)
            .await
        {
            Ok(message_id) => {
                {
                    let db = self.lock();
                    if let Err(error) = MetaRepo::set(db.conn(), &key, &message_id.0) {
                        eprintln!("status message seed failed: {error}");
                    }
                }
                if let Some(old) = previous
                    && old != message_id.0
                {
                    let retired = OutboundMessage {
                        selects: Vec::new(),
                        nonce: None,
                        content: crate::copy::name_event(&event.name, STATUS_RETIRED),
                        buttons: Vec::new(),
                    };
                    if let Err(error) = self
                        .discord
                        .edit_dm(&DiscordUserId::new(user_id), &MessageId::new(old), retired)
                        .await
                    {
                        eprintln!("old status message edit failed: {error}");
                    }
                }
            }
            Err(error) => {
                // The direct send failed (closed DM, rate limit, or transport).
                // The outbox and its fallback thread make the answer durable;
                // the person may get it after this command returns.
                eprintln!("status DM failed: {error}");
                let intent = format!(
                    "participant.status.{user_id}.{}",
                    crate::ids::random_hex_128().unwrap_or_default()
                );
                let _ = self
                    .notify_keyed(user_id, &content, buttons, Some(&intent), asks_file)
                    .await;
            }
        }
        Ok(())
    }

    /// The event that a person left, when they are in no other open event
    /// and no other signup is open. The bot sends such a person no DM
    /// (D-051).
    fn left_event(&self, user_id: &str) -> Result<Option<swap_db::EventRecord>, String> {
        let db = self.lock();
        let Some(left) =
            EventRepo::left_for_user(db.conn(), user_id).map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        if EventRepo::open_for_user(db.conn(), user_id)
            .map_err(|error| error.to_string())?
            .is_some()
        {
            return Ok(None);
        }
        let other_signup = EventRepo::signup_event(db.conn())
            .map_err(|error| error.to_string())?
            .is_some_and(|signup| signup.id != left.id);
        Ok((!other_signup).then_some(left))
    }

    /// Answer a person who left with an ephemeral message, not a DM.
    /// Returns true when the person left and the event is handled.
    async fn left_gate(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        allowed: Option<Action>,
    ) -> Result<bool, String> {
        let Some(event) = self.left_event(user_id)? else {
            return Ok(false);
        };
        // A blocked person gets the one neutral answer, whatever they press.
        if self.blocked_in(&event.id, user_id)? {
            self.reply(interaction, crate::blocks::BLOCKED_TEXT, Vec::new())
                .await;
            return Ok(true);
        }
        // The leave receipt's only button asks the host to restore the person;
        // the gate must let that one through (MSW-299).
        if allowed == Some(Action::AskRestore) {
            return Ok(false);
        }
        self.reply(
            interaction,
            crate::copy::LEFT_RESTORE,
            crate::delivery::restore_ask_button(&event.id),
        )
        .await;
        Ok(true)
    }

    /// Answer a removed person with the removal truth (D-058, D-125). The
    /// person never reads "You left", and no path promises a restore ask.
    async fn removed_gate(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
    ) -> Result<bool, String> {
        let removed = {
            let db = self.lock();
            swap_db::ParticipantRepo::get(db.conn(), event_id, user_id)
                .map_err(|error| error.to_string())?
                .is_some_and(|participant| participant.membership == swap_core::Membership::Removed)
        };
        if !removed {
            return Ok(false);
        }
        if self.blocked_in(event_id, user_id)? {
            self.reply(interaction, crate::blocks::BLOCKED_TEXT, Vec::new())
                .await;
            return Ok(true);
        }
        self.reply(interaction, crate::leave::REMOVED_REPLY, Vec::new())
            .await;
        Ok(true)
    }

    /// The removed event of a person who has no other open event. A slash
    /// command has no event id, so an active or pending membership elsewhere
    /// keeps the command on its normal path (D-058, D-125).
    fn removed_command_event(&self, user_id: &str) -> Result<Option<swap_db::EventRecord>, String> {
        let db = self.lock();
        if EventRepo::active_for_user(db.conn(), user_id)
            .map_err(|error| error.to_string())?
            .is_some()
            || EventRepo::open_for_user(db.conn(), user_id)
                .map_err(|error| error.to_string())?
                .is_some()
        {
            return Ok(None);
        }
        EventRepo::removed_for_user(db.conn(), user_id).map_err(|error| error.to_string())
    }

    fn blocked_everywhere(&self, user_id: &str) -> Result<bool, String> {
        let db = self.lock();
        crate::blocks::is_blocked_everywhere(db.conn(), user_id).map_err(|error| error.to_string())
    }

    /// True when the join this person could make is blocked. The event that
    /// can take the join decides: a block in another event must not keep the
    /// person out of this one (D-110), also when the target is still a Draft.
    /// With no join target, any block on an event that is still open answers
    /// the join too.
    fn blocked_from_join(&self, user_id: &str) -> Result<bool, String> {
        let db = self.lock();
        if let Some(event) =
            EventRepo::joinable_event(db.conn()).map_err(|error| error.to_string())?
        {
            return crate::blocks::is_blocked(db.conn(), &event.id, user_id)
                .map_err(|error| error.to_string());
        }
        crate::blocks::is_blocked_anywhere(db.conn(), user_id).map_err(|error| error.to_string())
    }

    fn blocked_in(&self, event_id: &str, user_id: &str) -> Result<bool, String> {
        let db = self.lock();
        crate::blocks::is_blocked(db.conn(), event_id, user_id).map_err(|error| error.to_string())
    }

    /// The one answer to a blocked person (D-110): the neutral reply to an
    /// interaction, and silence for a DM or a file. A file is marked done
    /// without a download, so a backfill does not fetch it later.
    async fn answer_blocked(&self, event: InboundEvent) -> Result<(), String> {
        match event {
            InboundEvent::SlashCommand { interaction, .. }
            | InboundEvent::Button { interaction, .. }
            | InboundEvent::SelectMenu { interaction, .. }
            | InboundEvent::ModalSubmit { interaction, .. } => {
                self.reply(&interaction, crate::blocks::BLOCKED_TEXT, Vec::new())
                    .await;
                Ok(())
            }
            InboundEvent::DmAttachment {
                user_id,
                channel_id,
                message_id,
                attachment,
                ..
            }
            | InboundEvent::ThreadAttachment {
                user_id,
                channel_id,
                message_id,
                attachment,
                ..
            } => {
                self.mark_processed(&user_id.0, &message_id.0, &attachment.id)?;
                self.update_cursor(&user_id.0, &channel_id.0, &message_id.0)?;
                Ok(())
            }
            InboundEvent::ThreadMessage { .. }
            | InboundEvent::DmText { .. }
            | InboundEvent::MemberJoin { .. } => Ok(()),
        }
    }

    /// Show the leave warning with a Confirm button. Nothing changes yet.
    async fn leave_prompt(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_hint: Option<&str>,
    ) -> Result<(), String> {
        let event = {
            let db = self.lock();
            match event_hint {
                Some(event_id) => {
                    let member = swap_db::ParticipantRepo::get(db.conn(), event_id, user_id)
                        .map_err(|error| error.to_string())?
                        .is_some_and(|participant| {
                            matches!(
                                participant.membership,
                                swap_core::Membership::SignedUp
                                    | swap_core::Membership::Seeded
                                    | swap_core::Membership::Active
                            )
                        });
                    EventRepo::get(db.conn(), event_id)
                        .map_err(|error| error.to_string())?
                        .filter(|event| {
                            member
                                && !matches!(
                                    event.state,
                                    swap_core::EventState::Reveal | swap_core::EventState::Archived
                                )
                        })
                }
                None => EventRepo::open_for_user(db.conn(), user_id)
                    .map_err(|error| error.to_string())?,
            }
        };
        let Some(event) = event else {
            let content = if self.left_event(user_id)?.is_some() {
                "You already left this swap."
            } else {
                "You are not in an open swap event."
            };
            self.answer(interaction, content, Vec::new(), Vec::new())
                .await;
            return Ok(());
        };
        let confirm = CustomId::new(
            event.id.as_str(),
            Action::ConfirmLeave,
            Some(leave_confirm_token(self.now())),
        )
        .map_err(|error| error.to_string())?;
        self.reply(
            interaction,
            LEAVE_WARNING,
            vec![Button {
                custom_id: confirm.to_string(),
                label: "Confirm: leave the event".to_string(),
                style: ButtonStyle::Danger,
            }],
        )
        .await;
        Ok(())
    }

    async fn confirm_leave(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
        token: Option<&str>,
    ) -> Result<(), String> {
        let now = self.now();
        if leave_confirm_expired(token, now) {
            self.reply(
                interaction,
                "This confirmation expired. Nothing changed. Press Leave event again, or type /swap leave in the event server.",
                Vec::new(),
            )
            .await;
            return Ok(());
        }
        let db = self.db.clone();
        let event = event_id.to_string();
        let user = user_id.to_string();
        let outcome = tokio::task::spawn_blocking(move || {
            let db = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            leave_event(&db, &event, &user, LeaveActor::Participant, now)
        })
        .await
        .map_err(|error| error.to_string())?;
        let content = match outcome {
            Ok(_) => {
                // D-090: the leave message is a DM, so a restore check can
                // read it. The button gets the usual short answer.
                let db = self.lock();
                enqueue_pending(
                    db.conn(),
                    event_id,
                    &PendingDelivery::Left {
                        user_id: user_id.to_string(),
                        event_id: event_id.to_string(),
                    },
                    now,
                )
                .map_err(|error| error.to_string())?;
                "You left this swap."
            }
            Err(EngineError::ParticipantLeft) => "You already left this swap.",
            Err(EngineError::ParticipantNotFound(_)) => "You are not in this swap event.",
            Err(error) => {
                eprintln!("leave failed: {error}");
                "The leave failed. Nothing changed. Try again or ask the host."
            }
        };
        self.answer(interaction, content, Vec::new(), Vec::new())
            .await;
        Ok(())
    }

    async fn restore_answer(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
        accept: bool,
    ) -> Result<(), String> {
        let outcome = {
            let db = self.lock();
            answer_restore(&db, event_id, user_id, accept, self.now())
        };
        let content = match outcome {
            Ok(RestoreAnswer::Restored) => {
                // D-124: `answer_restore` sent the one mode-aware welcome.
                "You are back in the swap."
            }
            Ok(RestoreAnswer::Declined) => {
                "You stay out of the event. The bot sends you no DMs unless the host asks you again."
            }
            Err(EngineError::NoPendingRestore) => "This restore request is closed.",
            Err(error) => {
                eprintln!("restore answer failed: {error}");
                "The answer was not saved. Ask the host."
            }
        };
        self.answer(interaction, content, Vec::new(), Vec::new())
            .await;
        Ok(())
    }

    /// Accept or decline one co-host invite (MSW-117). The engine re-checks
    /// the invite, so an expired invite cannot be accepted.
    async fn cohost_answer(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
        accept: bool,
    ) -> Result<(), String> {
        let outcome = {
            let db = self.lock();
            if accept {
                crate::cohost::accept_cohost_invite(&db, event_id, user_id, self.now())
            } else {
                crate::cohost::decline_cohost_invite(&db, event_id, user_id, self.now())
            }
        };
        let content = match outcome {
            Ok(()) if accept => {
                "You are a co-host. You can open rounds and make the day-to-day decisions. The host can revoke this role at any time."
            }
            Ok(()) => "You declined. Nothing in the event changed.",
            Err(crate::cohost::CoHostError::InviteExpired) => {
                "This invite expired after 7 days. Ask the host to invite you again."
            }
            Err(crate::cohost::CoHostError::AlreadyCoHost) => "You are already a co-host.",
            Err(crate::cohost::CoHostError::NoInvite) => {
                "This invite is closed. Ask the host to invite you again."
            }
            Err(error) => {
                eprintln!("co-host answer failed: {error}");
                "The answer was not saved. Ask the host."
            }
        };
        self.answer(interaction, content, Vec::new(), Vec::new())
            .await;
        Ok(())
    }

    /// One press on a co-host decision card (MSW-266). The answer edits the
    /// card in place: it becomes the receipt or the refusal, without buttons.
    async fn cohost_card_press(
        &self,
        interaction: &InteractionRef,
        user_id: &str,
        event_id: &str,
        token: Option<&str>,
    ) -> Result<(), String> {
        let Some(token) = token else {
            self.reply(
                interaction,
                "That button belongs to a card that no longer works. Ask for /swap needs in the event server.",
                Vec::new(),
            )
            .await;
            return Ok(());
        };
        let now = self.now();
        let answer = {
            let db = self.lock();
            crate::cohost_card::press(&db, event_id, user_id, token, now)
        };
        match answer {
            Ok(answer) => {
                self.answer(interaction, answer.content(), Vec::new(), Vec::new())
                    .await;
                // The decision queued the participant DM; wake the outbox.
                self.wake.notify_one();
                Ok(())
            }
            Err(crate::cohost::CoHostError::CardNotFound) => {
                self.reply(
                    interaction,
                    "That card is closed. Ask for /swap needs in the event server to see what waits.",
                    Vec::new(),
                )
                .await;
                Ok(())
            }
            Err(error) => {
                self.reply(interaction, &error.to_string(), Vec::new())
                    .await;
                Ok(())
            }
        }
    }

    /// One press on a host deadline card (MSW-281). The card exists only in
    /// the bot's private alert thread, so the press channel is the host check.
    async fn host_card_press(
        &self,
        interaction: &InteractionRef,
        event_id: &str,
        token: Option<&str>,
    ) -> Result<(), String> {
        let Some(token) = token else {
            self.reply(
                interaction,
                "That button belongs to a card that no longer works.",
                Vec::new(),
            )
            .await;
            return Ok(());
        };
        let now = self.now();
        let answer = {
            let db = self.lock();
            crate::delivery::press_host_card(
                &db,
                event_id,
                self.alert_channel.as_deref(),
                interaction.channel_id(),
                token,
                now,
            )
        };
        match answer {
            Ok(content) => {
                self.answer(interaction, &content, Vec::new(), Vec::new())
                    .await;
                // A decision may queue a participant DM; wake the outbox.
                self.wake.notify_one();
                Ok(())
            }
            Err(text) => {
                self.reply(interaction, &text, Vec::new()).await;
                Ok(())
            }
        }
    }

    /// `/swap needs`: one DM with the open co-host decisions and the same
    /// buttons. The first call sends it; later calls edit that same DM.
    async fn handle_needs(&self, user_id: &str) -> Result<(), String> {
        let now = self.now();
        let event = {
            let db = self.lock();
            match EventRepo::open_for_user(db.conn(), user_id).map_err(|error| error.to_string())? {
                Some(event) => Some(event),
                None => swap_db::CoHostRepo::active_event_for(db.conn(), user_id, now)
                    .map_err(|error| error.to_string())?,
            }
        };
        let Some(event) = event else {
            self.notify(user_id, "There is no open swap event for you.")
                .await;
            return Ok(());
        };
        let summary = {
            let db = self.lock();
            crate::cohost_card::summary(&db, &event.id, user_id, now)
                .map_err(|error| error.to_string())?
        };
        let Some(summary) = summary else {
            self.notify(
                user_id,
                "Only a co-host can ask for the decisions. The host runs this swap.",
            )
            .await;
            return Ok(());
        };
        let message = OutboundMessage {
            selects: Vec::new(),
            nonce: None,
            content: crate::copy::name_event(&event.name, &summary.content),
            buttons: summary.buttons.clone(),
        };
        let key = format!("cohost.needs.{}.{user_id}", event.id);
        let previous = {
            let db = self.lock();
            MetaRepo::get(db.conn(), &key).map_err(|error| error.to_string())?
        };
        if let Some(message_id) = previous
            && self
                .discord
                .edit_dm(
                    &DiscordUserId::new(user_id),
                    &MessageId::new(message_id),
                    message.clone(),
                )
                .await
                .is_ok()
        {
            return Ok(());
        }
        let content = message.content.clone();
        let buttons = summary.buttons.clone();
        match self
            .discord
            .send_dm(&DiscordUserId::new(user_id), message)
            .await
        {
            Ok(message_id) => {
                let db = self.lock();
                if let Err(error) = MetaRepo::set(db.conn(), &key, &message_id.0) {
                    eprintln!("co-host summary message seed failed: {error}");
                }
            }
            Err(error) => {
                // A closed DM or a transport error must not lose the list.
                // The outbox and its fallback thread make it durable.
                eprintln!("co-host needs DM failed: {error}");
                let _ = self
                    .notify_keyed(
                        user_id,
                        &content,
                        buttons,
                        Some(&format!("cohost.needs.{}.{user_id}", event.id)),
                        false,
                    )
                    .await;
            }
        }
        Ok(())
    }

    async fn reply(&self, interaction: &InteractionRef, content: &str, buttons: Vec<Button>) {
        if let Err(error) = self
            .discord
            .reply_ephemeral(
                interaction,
                InteractionReply {
                    selects: Vec::new(),
                    content: content.to_string(),
                    buttons,
                },
            )
            .await
        {
            eprintln!("ephemeral reply failed: {error}");
        }
    }

    /// A new visible message with components. It never edits the message that
    /// carries the pressed control, so a join message stays as the record.
    async fn new_message(
        &self,
        interaction: &InteractionRef,
        content: &str,
        buttons: Vec<Button>,
        selects: Vec<swap_discord::SelectMenu>,
    ) {
        if let Err(error) = self
            .discord
            .reply_message(
                interaction,
                InteractionReply {
                    selects,
                    content: content.to_string(),
                    buttons,
                },
            )
            .await
        {
            eprintln!("interaction message failed: {error}");
        }
    }

    /// Answer a component press in place: edit the message that carries the
    /// component. When the message is too old to edit, answer with a
    /// visible ephemeral message instead of failing.
    async fn answer(
        &self,
        interaction: &InteractionRef,
        content: &str,
        buttons: Vec<Button>,
        selects: Vec<swap_discord::SelectMenu>,
    ) {
        let message = OutboundMessage {
            selects: selects.clone(),
            nonce: None,
            content: content.to_string(),
            buttons: buttons.clone(),
        };
        if self
            .discord
            .update_interaction_message(interaction, message)
            .await
            .is_ok()
        {
            return;
        }
        if let Err(error) = self
            .discord
            .reply_ephemeral(
                interaction,
                InteractionReply {
                    selects,
                    content: content.to_string(),
                    buttons,
                },
            )
            .await
        {
            eprintln!("ephemeral reply failed: {error}");
        }
    }

    /// Queue a notice in the durable outbox. A row needs an event; with no
    /// event for this person, the notice goes out directly and an error is
    /// logged.
    async fn notify(&self, user_id: &str, content: &str) {
        self.notify_with(user_id, content, Vec::new()).await;
    }

    /// A notice that asks the person to send a file again. Its thread copy
    /// gets the @mention line (D-122, R4 participant M2).
    async fn notify_ask(&self, user_id: &str, content: &str) {
        self.notify_keyed(user_id, content, Vec::new(), None, true)
            .await;
    }

    /// A DM whose outbox key is `intent`, not its text (R3 S3), so the same
    /// text can go again for a new reason.
    async fn notify_once(&self, user_id: &str, content: &str, intent: &str) {
        self.notify_keyed(user_id, content, Vec::new(), Some(intent), false)
            .await;
    }

    /// A durable DM: the outbox delivers it with a nonce. Without an open
    /// event the bot sends it at once.
    async fn notify_with(&self, user_id: &str, content: &str, buttons: Vec<Button>) {
        self.notify_keyed(user_id, content, buttons, None, false)
            .await;
    }

    async fn notify_keyed(
        &self,
        user_id: &str,
        content: &str,
        buttons: Vec<Button>,
        intent: Option<&str>,
        file_ask: bool,
    ) -> bool {
        let delivery = if buttons.is_empty() {
            PendingDelivery::Dm {
                user_id: user_id.to_string(),
                content: content.to_string(),
                file_ask,
            }
        } else {
            PendingDelivery::ButtonDm {
                user_id: user_id.to_string(),
                content: content.to_string(),
                buttons: buttons.clone(),
                file_ask,
            }
        };
        let (queued, event_id, event_name, has_event) = {
            let db = self.lock();
            let event = EventRepo::open_for_user(db.conn(), user_id)
                .and_then(|event| match event {
                    Some(event) => Ok(Some(event)),
                    None => EventRepo::signup_event(db.conn()),
                })
                .map_err(|error| error.to_string());
            match event {
                Ok(Some(event)) => (
                    match intent {
                        Some(intent) => crate::delivery::enqueue_pending_once(
                            db.conn(),
                            &event.id,
                            &delivery,
                            intent,
                            self.now(),
                        ),
                        None => enqueue_pending(db.conn(), &event.id, &delivery, self.now()),
                    }
                    .map_err(|error| error.to_string()),
                    event.id,
                    event.name,
                    true,
                ),
                Ok(None) => (Ok(false), String::new(), String::new(), false),
                Err(error) => (Err(error), String::new(), String::new(), true),
            }
        };
        match queued {
            // The row is in the outbox. The worker owns the send and its
            // retry, so this path never sends a second copy.
            Ok(true) => {
                self.wake.notify_one();
                true
            }
            // An event exists but the row was already queued, or a leaver
            // block refused it. A pending row must not duplicate. An intent
            // names one occurrence, so a sent row suppresses it. A static
            // answer with no intent is a new command: a sent row must not
            // swallow it (D-127).
            Ok(false) if has_event => {
                if intent.is_some() {
                    return false;
                }
                let sent = {
                    let db = self.lock();
                    let id =
                        crate::delivery::pending_row_id(&event_id, &delivery, None, self.now());
                    DeliveryRepo::get(db.conn(), &id)
                        .ok()
                        .flatten()
                        .is_some_and(|row| row.status == "sent")
                };
                if !sent {
                    return false;
                }
                let queued = {
                    let db = self.lock();
                    crate::delivery::enqueue_pending_occurrence(
                        db.conn(),
                        &event_id,
                        &delivery,
                        self.now(),
                    )
                    .map_err(|error| error.to_string())
                };
                match queued {
                    Ok(true) => {
                        self.wake.notify_one();
                        true
                    }
                    Ok(false) => false,
                    Err(error) => {
                        eprintln!("notice enqueue failed: {error}");
                        false
                    }
                }
            }
            queued => {
                if let Err(error) = queued {
                    eprintln!("notice enqueue failed: {error}");
                }
                if let Err(error) = self
                    .discord
                    .send_dm(
                        &DiscordUserId::new(user_id),
                        OutboundMessage {
                            selects: Vec::new(),
                            content: crate::copy::name_event(&event_name, content),
                            buttons,
                            nonce: None,
                        },
                    )
                    .await
                {
                    eprintln!("notice DM failed: {error}");
                }
                true
            }
        }
    }

    fn mark_processed(
        &self,
        user_id: &str,
        message_id: &str,
        attachment_id: &str,
    ) -> Result<(), String> {
        let db = self.lock();
        ProcessedAttachmentRepo::mark(db.conn(), user_id, message_id, attachment_id, self.now())
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn update_cursor(
        &self,
        user_id: &str,
        channel_id: &str,
        message_id: &str,
    ) -> Result<(), String> {
        let db = self.lock();
        DmCursorRepo::upsert(db.conn(), user_id, channel_id, Some(message_id), self.now())
            .map_err(|error| error.to_string())
    }
}

/// The one host alert after an outage (D-054).
/// The upload limit for the join copy. The interaction payload names the
/// reader's limit; the event setting is the ceiling. Never a hardcoded 20 MB.
fn upload_limit_mib(payload: Option<u64>, settings: &EventSettings) -> u64 {
    let bytes = payload
        .map(|limit| limit.min(settings.max_file_bytes))
        .unwrap_or(settings.max_file_bytes);
    (bytes / (1024 * 1024)).max(1)
}

fn welcome_back(outage: &crate::engine::OutageReport) -> String {
    let length = crate::engine::human_duration(outage.to - outage.from);
    let held = if outage.tracks.is_empty() {
        "No deadline fell inside the window.".to_string()
    } else {
        format!(
            "No deadline inside the window expired. Held tracks: {}. Recommended: extend them by {length} with the welcome-back card in the host app.",
            outage.tracks.join(", ")
        )
    };
    // One line per person names what the bot never sent (MSW-270).
    let undelivered = if outage.undelivered.is_empty() {
        String::new()
    } else {
        format!(
            " These messages did not leave the bot: {}.",
            outage.undelivered.join("; ")
        )
    };
    format!(
        "Welcome back. The bot was offline for {length}, from <t:{}:f> to <t:{}:f>. {held}{undelivered} Commands and buttons sent in that time did not reach the bot. A person who ran /swap join during the outage must run it again.",
        outage.from, outage.to
    )
}

/// Every participant of an event that waits for a restore check.
fn restored_participants(conn: &swap_db::Connection) -> Result<Vec<String>, swap_db::DbError> {
    let Some(pending) = swap_db::restore_recovery::pending(conn)? else {
        return Ok(Vec::new());
    };
    let mut users = Vec::new();
    for event_id in &pending.events {
        users.extend(
            swap_db::ParticipantRepo::list_for_event(conn, event_id)?
                .into_iter()
                .map(|participant| participant.user_id),
        );
    }
    Ok(users)
}

/// The private answer to a command or button. The real answer is a DM, or
/// the one private thread when the DMs are closed.
/// S8: the answer when storing an edit fails for a reason the person
/// cannot fix, such as a disk or database error.
const EDIT_NOT_STORED: &str = "The bot could not store your file. Send it again in a few minutes. If it fails again, tell the host.";
/// A file whose message is older than the newest stored file. The intake
/// keeps the newer bytes, so this message is not stored.
const OLDER_FILE_TEXT: &str = "That file is older than the latest file for your turn, so the newer file stays. Send a newer file if this one is your current edit.";

const ACK_TEXT: &str = "Got it. The bot answers in your direct messages, or in your private thread if your DMs are closed.";

/// The field of the note form (D-117).
const NOTE_FIELD: &str = "note";

const HELP_TEXT: &str = "Offers and files come here in this chat.
When a track is offered, press Claim or Skip.
Send the file here in this chat. A file too big to attach? Send a direct download link to it instead, alone in its message.
If your DMs are closed, the bot uses a private thread: mention the bot in the same message as your file or link.
The newest file counts while the track has not gone on to the next person, and a late file counts while the host decides.
While you hold a track, its card stays in this chat.
The card has Extend, Pause offers, Leave event, Skip, Name the track, and Step in.
Pause offers stops new offers and keeps your current track. Press Resume offers to start them again.
Step in asks you first when a track needs an extra editor. It is for rounds mode.
A second account counts as you only after the host links it.

/swap status shows your turns.
/swap pause stops new offers; /swap resume starts them again.
/swap leave leaves the event.
Run these commands in the event server.";

/// The one answer to a file from a person who left (D-051). The button lets
/// them ask to come back (idea 6).
const LEFT_FILE_TEXT: &str = "You left this swap, so the bot did not keep this file. If you want to come back, ask the host with the button below.";

/// D-123: Step in is a real opt-in. The answer says what changed and how to
/// undo it.
const STEP_IN_ON: &str = "You stepped in. When a track needs an extra editor, you are asked before others. The offer arrives here: press Claim to take it or Skip to pass. Press Stepped in again to undo this.";
const STEP_IN_OFF: &str =
    "You no longer step in. You can still get an extra track when no one else can take it.";
const STEP_IN_NO_EVENT: &str = "You are not in a running swap, so there is nothing to step in to.";

const NO_OPEN_OFFER: &str = "You have no open offer.";

const CHOICE_FAILED: &str = "That did not work. Try again in a minute.";

const NO_CLAIMED_TRACK: &str = "You have no claimed track to extend. Claim an offer first.";

const NOT_YOURS: &str = "These buttons belong to another participant. Nothing changed.";

fn signups_closed(queue: bool) -> String {
    format!(
        "{}, so your track limit stays as it is.",
        crate::copy::first_step_closed(queue)
    )
}

/// The answer when a button names an offer that is no longer open.
const OLD_OFFER: &str = "That offer ended; nothing changed.";

/// The answer to an Extend button whose token holds an earlier deadline. The
/// turn is still the person's; only the button is stale (R7 participant S9).
const STALE_EXTEND: &str =
    "This Extend is for an earlier deadline. Your track is still yours; press Extend on your card.";

impl InboundService {
    pub async fn process(&self, event: InboundEvent) -> Result<(), String> {
        if !self.wait_for_backfill(&event.user_id().0).await {
            return Err("the inbound service is stopped".to_string());
        }
        let result = self.process_inner(event).await;
        self.wake.notify_one();
        result
    }

    async fn process_inner(&self, event: InboundEvent) -> Result<(), String> {
        // D-110: a block for every event comes before any other rule. The
        // person gets one neutral reply to an interaction, and no answer to a
        // DM or a file. The file is never downloaded.
        if self.blocked_everywhere(&event.user_id().0)? {
            return self.answer_blocked(event).await;
        }
        match event {
            InboundEvent::DmAttachment {
                user_id,
                channel_id,
                message_id,
                author_name,
                author_handle,
                attachment,
            } => {
                self.handle_attachment(
                    &user_id,
                    &channel_id,
                    &message_id.0,
                    Author {
                        name: author_name.as_deref(),
                        handle: author_handle.as_deref(),
                    },
                    &attachment,
                )
                .await
            }
            InboundEvent::ThreadAttachment {
                user_id,
                channel_id,
                message_id,
                author_name,
                author_handle,
                attachment,
            } => {
                self.handle_thread_attachment(
                    &user_id,
                    &channel_id,
                    &message_id.0,
                    Author {
                        name: author_name.as_deref(),
                        handle: author_handle.as_deref(),
                    },
                    &attachment,
                )
                .await
            }
            InboundEvent::ThreadMessage {
                user_id,
                channel_id,
                ..
            } => self.handle_thread_message(&user_id, &channel_id).await,
            InboundEvent::DmText { user_id, .. } => self.handle_dm_text(&user_id.0).await,
            InboundEvent::Button {
                interaction,
                user_id,
                custom_id,
                ..
            } => {
                if self
                    .removed_gate(&interaction, &user_id.0, custom_id.event_id())
                    .await?
                {
                    return Ok(());
                }
                match custom_id.action() {
                    Action::Leave => {
                        self.leave_prompt(&interaction, &user_id.0, Some(custom_id.event_id()))
                            .await
                    }
                    Action::ConfirmLeave => {
                        self.confirm_leave(
                            &interaction,
                            &user_id.0,
                            custom_id.event_id(),
                            custom_id.token(),
                        )
                        .await
                    }
                    Action::ConfirmRestore | Action::DeclineRestore => {
                        self.restore_answer(
                            &interaction,
                            &user_id.0,
                            custom_id.event_id(),
                            custom_id.action() == Action::ConfirmRestore,
                        )
                        .await
                    }
                    Action::CoHostAccept | Action::CoHostDecline => {
                        self.cohost_answer(
                            &interaction,
                            &user_id.0,
                            custom_id.event_id(),
                            custom_id.action() == Action::CoHostAccept,
                        )
                        .await
                    }
                    Action::CoHostDecide => {
                        self.cohost_card_press(
                            &interaction,
                            &user_id.0,
                            custom_id.event_id(),
                            custom_id.token(),
                        )
                        .await
                    }
                    Action::HostDecide => {
                        self.host_card_press(&interaction, custom_id.event_id(), custom_id.token())
                            .await
                    }
                    _ if self
                        .left_gate(&interaction, &user_id.0, Some(custom_id.action()))
                        .await? =>
                    {
                        Ok(())
                    }
                    Action::OfferHelp => {
                        if let Some(assignment_id) = custom_id.token()
                            && !self.offer_is_open(
                                custom_id.event_id(),
                                &user_id.0,
                                assignment_id,
                            )?
                        {
                            self.reply(&interaction, OLD_OFFER, Vec::new()).await;
                            return Ok(());
                        }
                        // Private answer. The offer itself stays one line.
                        self.reply(&interaction, OFFER_EXPLANATION, Vec::new())
                            .await;
                        Ok(())
                    }
                    Action::Claim => {
                        if let Some(assignment_id) = custom_id.token()
                            && !self.offer_is_open(
                                custom_id.event_id(),
                                &user_id.0,
                                assignment_id,
                            )?
                        {
                            self.reply(&interaction, OLD_OFFER, Vec::new()).await;
                            return Ok(());
                        }
                        // The answer is ephemeral until the claim commits. The
                        // offer card keeps its buttons if the claim fails.
                        self.reply(&interaction, "Checking this offer…", Vec::new())
                            .await;
                        self.handle_claim(
                            &interaction,
                            custom_id.event_id(),
                            &user_id.0,
                            custom_id.token(),
                        )
                        .await
                    }
                    Action::Skip => {
                        if let Some(assignment_id) = custom_id.token()
                            && !self.offer_is_open(
                                custom_id.event_id(),
                                &user_id.0,
                                assignment_id,
                            )?
                        {
                            self.reply(&interaction, OLD_OFFER, Vec::new()).await;
                            return Ok(());
                        }
                        self.reply(&interaction, "Checking this skip…", Vec::new())
                            .await;
                        self.handle_skip(
                            &interaction,
                            custom_id.event_id(),
                            &user_id.0,
                            custom_id.token(),
                        )
                        .await
                    }
                    Action::SkipAsk => {
                        let Some(assignment_id) = custom_id.token() else {
                            self.reply(&interaction, OLD_OFFER, Vec::new()).await;
                            return Ok(());
                        };
                        if !self.turn_is_open(custom_id.event_id(), &user_id.0, assignment_id)? {
                            self.reply(&interaction, OLD_OFFER, Vec::new()).await;
                            return Ok(());
                        }
                        let turn = {
                            let db = self.lock();
                            AssignmentRepo::get(db.conn(), assignment_id)
                                .map_err(|error| error.to_string())?
                                .map(|turn| crate::copy::turn_name(db.conn(), &turn))
                        };
                        let Some(turn) = turn else {
                            self.reply(&interaction, OLD_OFFER, Vec::new()).await;
                            return Ok(());
                        };
                        let confirm = CustomId::new(
                            custom_id.event_id(),
                            Action::SkipConfirm,
                            Some(assignment_id.to_string()),
                        )
                        .map_err(|error| error.to_string())?;
                        let keep = CustomId::new(custom_id.event_id(), Action::SkipCancel, None)
                            .map_err(|error| error.to_string())?;
                        self.reply(
                            &interaction,
                            &crate::copy::skip_confirm(turn),
                            vec![
                                Button {
                                    custom_id: confirm.to_string(),
                                    label: "Skip the track".to_string(),
                                    style: ButtonStyle::Danger,
                                },
                                Button {
                                    custom_id: keep.to_string(),
                                    label: "Keep it".to_string(),
                                    style: ButtonStyle::Secondary,
                                },
                            ],
                        )
                        .await;
                        Ok(())
                    }
                    Action::SkipConfirm => {
                        let Some(assignment_id) = custom_id.token() else {
                            self.reply(&interaction, OLD_OFFER, Vec::new()).await;
                            return Ok(());
                        };
                        if !self.turn_is_open(custom_id.event_id(), &user_id.0, assignment_id)? {
                            self.reply(&interaction, OLD_OFFER, Vec::new()).await;
                            return Ok(());
                        }
                        self.reply(&interaction, "Checking this skip…", Vec::new())
                            .await;
                        self.handle_skip(
                            &interaction,
                            custom_id.event_id(),
                            &user_id.0,
                            Some(assignment_id),
                        )
                        .await
                    }
                    Action::SkipCancel => {
                        self.reply(&interaction, "Nothing changed.", Vec::new())
                            .await;
                        Ok(())
                    }
                    Action::AskRestore => {
                        self.ask_restore(&interaction, &user_id.0, custom_id.event_id())
                            .await
                    }
                    Action::ExtendAsk => {
                        self.extend_ask(
                            &interaction,
                            &user_id.0,
                            custom_id.event_id(),
                            custom_id.token(),
                        )
                        .await
                    }
                    Action::ExtendConfirm => {
                        self.extend_confirm(
                            &interaction,
                            &user_id.0,
                            custom_id.event_id(),
                            custom_id.token(),
                        )
                        .await
                    }
                    Action::ExtendCancel => {
                        self.answer(&interaction, "Nothing changed.", Vec::new(), Vec::new())
                            .await;
                        Ok(())
                    }
                    Action::Pause => {
                        self.pause_ask(&interaction, &user_id.0, custom_id.event_id())
                            .await
                    }
                    Action::PauseConfirm => {
                        self.pause_button(&interaction, &user_id.0, custom_id.event_id(), true)
                            .await
                    }
                    Action::Resume => {
                        self.pause_button(&interaction, &user_id.0, custom_id.event_id(), false)
                            .await
                    }
                    Action::StepIn => {
                        let text = self.step_in(&user_id.0, Some(custom_id.event_id())).await?;
                        self.reply(&interaction, &text, Vec::new()).await;
                        Ok(())
                    }
                    Action::Extend => {
                        self.extend_button(
                            &interaction,
                            &user_id.0,
                            custom_id.event_id(),
                            custom_id.token(),
                        )
                        .await
                    }
                    // D-117: the timezone picker is gone. An old button answers
                    // once and changes nothing.
                    Action::Region | Action::Zone => {
                        self.reply(&interaction, crate::copy::TIMEZONE_GONE, Vec::new())
                            .await;
                        Ok(())
                    }
                    Action::Tracks => {
                        let Some(value) = self
                            .owned_value(&interaction, &user_id.0, custom_id.token())
                            .await
                        else {
                            return Ok(());
                        };
                        self.tracks_choice(
                            &interaction,
                            &user_id.0,
                            custom_id.event_id(),
                            value,
                            None,
                        )
                        .await
                    }
                    Action::Title => {
                        self.title_button(&interaction, &user_id.0, &custom_id)
                            .await
                    }
                    Action::Note => self.note_button(&interaction, &user_id.0, &custom_id).await,
                    _ => Ok(()),
                }
            }
            InboundEvent::SelectMenu {
                interaction,
                user_id,
                custom_id,
                values,
                ..
            } => {
                if self
                    .removed_gate(&interaction, &user_id.0, custom_id.event_id())
                    .await?
                {
                    return Ok(());
                }
                if self.left_gate(&interaction, &user_id.0, None).await? {
                    return Ok(());
                }
                let Some(value) = self
                    .owned_value(&interaction, &user_id.0, custom_id.token())
                    .await
                else {
                    return Ok(());
                };
                let chosen = values.first().map(String::as_str);
                match custom_id.action() {
                    Action::Tracks => {
                        self.tracks_choice(
                            &interaction,
                            &user_id.0,
                            custom_id.event_id(),
                            value,
                            chosen,
                        )
                        .await
                    }
                    _ => {
                        self.reply(&interaction, CHOICE_FAILED, Vec::new()).await;
                        Ok(())
                    }
                }
            }
            InboundEvent::ModalSubmit {
                interaction,
                user_id,
                custom_id,
                fields,
                ..
            } => {
                if self
                    .removed_gate(&interaction, &user_id.0, custom_id.event_id())
                    .await?
                {
                    return Ok(());
                }
                if self.left_gate(&interaction, &user_id.0, None).await? {
                    return Ok(());
                }
                match custom_id.action() {
                    Action::Title => {
                        self.title_submit(&interaction, &user_id.0, &custom_id, &fields)
                            .await
                    }
                    Action::Note => {
                        self.note_submit(&interaction, &user_id.0, &custom_id, &fields)
                            .await
                    }
                    Action::Tracks => {
                        let Some(value) = self
                            .owned_value(&interaction, &user_id.0, custom_id.token())
                            .await
                        else {
                            return Ok(());
                        };
                        if value != "other" {
                            self.reply(&interaction, CHOICE_FAILED, Vec::new()).await;
                            return Ok(());
                        }
                        let raw = fields.get(LIMIT_FIELD).map(String::as_str).unwrap_or("");
                        self.tracks_choice(
                            &interaction,
                            &user_id.0,
                            custom_id.event_id(),
                            raw,
                            None,
                        )
                        .await
                    }
                    _ => {
                        self.reply(&interaction, CHOICE_FAILED, Vec::new()).await;
                        Ok(())
                    }
                }
            }
            InboundEvent::SlashCommand {
                interaction,
                user_id,
                author_name,
                command,
                ..
            } => {
                // D-058/D-125: a removed person reads the removal truth for
                // every command, not a leave sentence or a stranger answer.
                // `/swap join` keeps its path: it can join a new event, and
                // the join handler names a removal in the event in hand.
                if command != swap_discord::SlashCommand::Join
                    && self.removed_command_event(&user_id.0)?.is_some()
                {
                    self.reply(&interaction, crate::leave::REMOVED_REPLY, Vec::new())
                        .await;
                    return Ok(());
                }
                if command == swap_discord::SlashCommand::Leave {
                    return self.leave_prompt(&interaction, &user_id.0, None).await;
                }
                if self.left_gate(&interaction, &user_id.0, None).await? {
                    return Ok(());
                }
                // D-110: a block for the open signup event answers the join
                // with the neutral reply, and nothing else happens.
                if command == swap_discord::SlashCommand::Join
                    && self.blocked_from_join(&user_id.0)?
                {
                    self.reply(&interaction, crate::blocks::BLOCKED_TEXT, Vec::new())
                        .await;
                    return Ok(());
                }
                // Discord needs an answer within three seconds, or it shows
                // "The application did not respond". The real answer is a DM.
                self.reply(&interaction, ACK_TEXT, Vec::new()).await;
                match command {
                    swap_discord::SlashCommand::Claim => {
                        let Some(event_id) = self.active_event(&user_id.0).await? else {
                            self.notify(&user_id.0, "There is no active swap event for you.")
                                .await;
                            return Ok(());
                        };
                        self.handle_claim(&interaction, &event_id, &user_id.0, None)
                            .await
                    }
                    swap_discord::SlashCommand::Skip => {
                        let Some(event_id) = self.active_event(&user_id.0).await? else {
                            self.notify(&user_id.0, "There is no active swap event for you.")
                                .await;
                            return Ok(());
                        };
                        let open = [
                            swap_core::AssignmentStatus::Offered,
                            swap_core::AssignmentStatus::Claimed,
                            swap_core::AssignmentStatus::Overdue,
                        ];
                        if self
                            .open_turn(&event_id, &user_id.0, &open)
                            .await?
                            .is_none()
                        {
                            return Ok(());
                        }
                        self.handle_skip(&interaction, &event_id, &user_id.0, None)
                            .await
                    }
                    swap_discord::SlashCommand::Extend => {
                        let Some(event_id) = self.active_event(&user_id.0).await? else {
                            self.notify(&user_id.0, "There is no active swap event for you.")
                                .await;
                            return Ok(());
                        };
                        self.extend_command(&event_id, &user_id.0).await
                    }
                    swap_discord::SlashCommand::Title => {
                        let Some(event_id) = self.active_event(&user_id.0).await? else {
                            self.notify(&user_id.0, "There is no active swap event for you.")
                                .await;
                            return Ok(());
                        };
                        self.title_command(&event_id, &user_id.0).await
                    }
                    swap_discord::SlashCommand::Join => {
                        self.handle_join(
                            &interaction,
                            &user_id.0,
                            author_name.as_deref(),
                            interaction.attachment_size_limit(),
                        )
                        .await
                    }
                    swap_discord::SlashCommand::Status => self.handle_status(&user_id.0).await,
                    swap_discord::SlashCommand::Needs => self.handle_needs(&user_id.0).await,
                    swap_discord::SlashCommand::StepIn => {
                        let text = self.step_in(&user_id.0, None).await?;
                        self.notify(&user_id.0, &text).await;
                        Ok(())
                    }
                    swap_discord::SlashCommand::Pause => {
                        let Some(event_id) = self.active_event(&user_id.0).await? else {
                            self.notify(&user_id.0, "There is no active swap event for you.")
                                .await;
                            return Ok(());
                        };
                        let now = self.clock.now();
                        let result = {
                            let db = self.lock();
                            set_participant_ready(&db, &event_id, &user_id.0, false, now)
                        };
                        match result {
                            Ok(()) => {
                                let open_until = {
                                    let db = self.lock();
                                    AssignmentRepo::list_for_event(db.conn(), &event_id)
                                        .map_err(|error| error.to_string())?
                                        .into_iter()
                                        .find(|turn| {
                                            turn.participant_id == user_id.0
                                                && turn.status
                                                    == swap_core::AssignmentStatus::Offered
                                        })
                                        .and_then(|turn| turn.claim_deadline_at.or(turn.due_at))
                                };
                                let mut content = crate::copy::paused_text(
                                    &self.given_up_rounds(&event_id, &user_id.0),
                                );
                                if let Some(due) = open_until {
                                    let paused_event = {
                                        let db = self.lock();
                                        EventRepo::get(db.conn(), &event_id)
                                            .ok()
                                            .flatten()
                                            .is_some_and(|event| {
                                                event.state == swap_core::EventState::Paused
                                            })
                                    };
                                    if paused_event {
                                        // The event pause shifts this time on
                                        // resume, so the stored time can read
                                        // as passed.
                                        content.push_str(
                                            " Your open offer is still yours. The claim time moves when the event resumes.",
                                        );
                                    } else {
                                        content.push_str(&format!(
                                            " Your open offer is still yours until <t:{due}:f> (<t:{due}:R>)."
                                        ));
                                    }
                                }
                                self.notify(&user_id.0, &content).await;
                                self.refresh_track_card(&event_id, &user_id.0).await;
                                Ok(())
                            }
                            Err(error) => Err(error.to_string()),
                        }
                    }
                    swap_discord::SlashCommand::Resume => {
                        let Some(event_id) = self.active_event(&user_id.0).await? else {
                            self.notify(&user_id.0, "There is no active swap event for you.")
                                .await;
                            return Ok(());
                        };
                        let now = self.clock.now();
                        let result = {
                            let db = self.lock();
                            set_participant_ready(&db, &event_id, &user_id.0, true, now)
                        };
                        match result {
                            Ok(()) => {
                                self.notify(
                                    &user_id.0,
                                    "You're back. Your next offer arrives here if there is one.",
                                )
                                .await;
                                self.refresh_track_card(&event_id, &user_id.0).await;
                                Ok(())
                            }
                            Err(error) => Err(error.to_string()),
                        }
                    }
                    swap_discord::SlashCommand::Help => {
                        self.notify(&user_id.0, HELP_TEXT).await;
                        // The card replaces the list of commands.
                        if let Some(event_id) = self.active_event(&user_id.0).await? {
                            self.refresh_track_card(&event_id, &user_id.0).await;
                        }
                        Ok(())
                    }
                    _ => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }
}

#[async_trait]
impl InboundHandler for InboundService {
    async fn handle(&self, event: InboundEvent) -> Result<(), String> {
        let user_id = event.user_id().0.clone();
        // R10-1: a host file insert ranks above every message that arrived
        // before it. Record the receipt here, before a link download starts,
        // so its completion cannot outrank a host correction.
        let message_id = match &event {
            InboundEvent::DmAttachment { message_id, .. }
            | InboundEvent::ThreadAttachment { message_id, .. }
            | InboundEvent::ThreadMessage { message_id, .. }
            | InboundEvent::DmText { message_id, .. } => Some(message_id.0.as_str()),
            _ => None,
        };
        if let Some(message_id) = message_id {
            let db = self.lock();
            remember_received_message(db.conn(), message_id).map_err(|error| error.to_string())?;
        }
        // D-090: during the restore check a button or a command gets one
        // answer and does not run later. A DM file waits for the backfill.
        let interaction = match &event {
            InboundEvent::SlashCommand { interaction, .. }
            | InboundEvent::Button { interaction, .. }
            | InboundEvent::SelectMenu { interaction, .. }
            | InboundEvent::ModalSubmit { interaction, .. } => Some(interaction),
            InboundEvent::DmAttachment { .. }
            | InboundEvent::ThreadAttachment { .. }
            | InboundEvent::ThreadMessage { .. }
            | InboundEvent::DmText { .. }
            | InboundEvent::MemberJoin { .. } => None,
        };
        if let Some(interaction) = interaction
            && self.holds(&user_id)
        {
            self.reply(interaction, crate::restore_recovery::PAUSE_TEXT, Vec::new())
                .await;
            return Ok(());
        }
        // S1: a link download can take up to two minutes. It runs outside
        // the per-person queue, so the person's button presses never wait
        // behind it; Discord drops a press that gets no answer in 3 seconds.
        // One link at a time for each person keeps the order of their links.
        // R6 participant M4: a link in the private thread takes the same
        // path, so Claim and Extend never wait behind it there either.
        if is_link_event(&event) {
            let first = self
                .links_in_flight
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(user_id.clone());
            if !first {
                self.notify(&user_id, crate::copy::LINK_BUSY).await;
                return Ok(());
            }
            let service = self.clone();
            tokio::spawn(async move {
                if let Err(error) = service.process(event).await {
                    eprintln!("link event failed: {error}");
                }
                service
                    .links_in_flight
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .remove(&user_id);
            });
            return Ok(());
        }
        self.queue_sender(&user_id)?
            .send(event)
            .map_err(|_| "the inbound queue is closed".to_string())
    }

    /// Discord does not replay the gap. A gateway window is an outage
    /// (MSW-270): recover it exactly as a restart, so a deadline that fell
    /// inside the window is held before the backfill or the tick can expire
    /// it. Then gate live events for every known participant and let the
    /// dispatcher run the backfill now.
    async fn reconnected(&self) {
        let outage = {
            let db = self.lock();
            crate::engine::recover_outage(&db, self.now())
        };
        match outage {
            Ok(Some(outage)) => {
                self.worker
                    .notify_host(self.discord.as_ref(), &welcome_back(&outage))
                    .await;
            }
            Ok(None) => {}
            Err(error) => eprintln!("gateway outage recovery failed: {error}"),
        }
        self.mark_backfill_pending();
        self.gateway_down.store(false, Ordering::SeqCst);
        self.wake.notify_one();
    }

    /// Hold live events and the deadline tick from the moment the gateway
    /// closes, not only from the reconnect. Record the moment once, so the
    /// window keeps its start while the loop runs.
    async fn disconnected(&self) {
        self.gateway_down.store(true, Ordering::SeqCst);
        {
            let db = self.lock();
            if let Err(error) = crate::engine::record_gateway_offline(&db, self.now()) {
                eprintln!("gateway offline record failed: {error}");
            }
        }
        self.mark_backfill_pending();
    }
}

/// True when the event is a file link that downloads off the serial queue
/// (D-125). A private-thread link is the same download as a DM link.
fn is_link_event(event: &InboundEvent) -> bool {
    match event {
        InboundEvent::DmAttachment { attachment, .. }
        | InboundEvent::ThreadAttachment { attachment, .. } => attachment.is_link(),
        _ => false,
    }
}

const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;
/// How long the channel backfill may run before the tick moves on.
const BACKFILL_TIMEOUT_SECS: u64 = 60;

/// Discord message ids carry a millisecond timestamp. A backfill can return an
/// attachment from before the current claim. Accept it only when the id is
/// numeric and not more than the skew window older than the claim.
fn message_is_current(message_id: &str, cutoff_secs: i64) -> bool {
    message_sent_at(message_id)
        .is_none_or(|sent_at| sent_at + crate::clock::CLOCK_SKEW_SECS >= cutoff_secs)
}

/// The message send time of the newest stored file for one track. The files
/// table is keyed by processing order, so the send time lives beside it in
/// the event metadata.
fn file_source_key(event_id: &str, track_code: &str) -> String {
    format!("file.source:{event_id}:{track_code}")
}

/// The newest Discord message that the bot has received (R10-1). The value is
/// the message id, so two messages in the same millisecond keep their order.
const LAST_RECEIVED_KEY: &str = "discord.last-received-order";

/// A stored value below this is a millisecond time from an older build, not a
/// message id. A Discord id was about 1.4e18 in 2026; a time was about 1.7e12.
const FIRST_MESSAGE_ID: i64 = 1_000_000_000_000_000;

/// The smallest id at a millisecond time. An older build stored the time, so
/// its value compares as the first message of that millisecond.
fn order_at_ms(millis: i64) -> i64 {
    (millis - DISCORD_EPOCH_MS).max(0).saturating_mul(1 << 22)
}

fn stored_order(value: i64) -> i64 {
    if value < FIRST_MESSAGE_ID {
        order_at_ms(value)
    } else {
        value
    }
}

/// The order of a Discord message, from its snowflake id. The increment part
/// keeps the order of two messages that share a millisecond (R10-1).
pub(crate) fn message_order_id(message_id: &str) -> Option<i64> {
    message_id.parse::<i64>().ok()
}

fn latest_file_source(
    conn: &swap_db::Connection,
    event_id: &str,
    track_code: &str,
) -> Result<Option<i64>, EngineError> {
    Ok(MetaRepo::get(conn, &file_source_key(event_id, track_code))?
        .and_then(|raw| raw.parse::<i64>().ok())
        .map(stored_order))
}

fn latest_received_order(conn: &swap_db::Connection) -> Result<Option<i64>, EngineError> {
    Ok(MetaRepo::get(conn, LAST_RECEIVED_KEY)?
        .and_then(|raw| raw.parse::<i64>().ok())
        .map(stored_order))
}

/// Record that a message arrived. The host file barrier reads this order
/// (R10-1). A test id that is not a snowflake has no order and is ignored.
pub(crate) fn remember_received_message(
    conn: &swap_db::Connection,
    message_id: &str,
) -> Result<(), EngineError> {
    let Some(order) = message_order_id(message_id) else {
        return Ok(());
    };
    let current = latest_received_order(conn)?;
    if current.is_none_or(|current| order > current) {
        MetaRepo::set(conn, LAST_RECEIVED_KEY, &order.to_string())?;
    }
    Ok(())
}

/// The source order for a host file insert. It ranks above every message that
/// the bot has received, so a link that arrived before the insert stays
/// older. With no received message, the host insert clock is the only order
/// there is; a host clock ahead of Discord can then reject a newer link until
/// the first message arrives (the documented clock-skew tradeoff, R11).
pub(crate) fn host_file_source(conn: &swap_db::Connection, now: i64) -> Result<i64, EngineError> {
    Ok(latest_received_order(conn)?.map_or_else(
        || order_at_ms(now * 1_000),
        |latest| latest.saturating_add(1),
    ))
}

pub(crate) fn remember_file_source(
    conn: &swap_db::Connection,
    event_id: &str,
    track_code: &str,
    sent_at: i64,
) -> Result<(), EngineError> {
    let key = file_source_key(event_id, track_code);
    let sent_at = stored_order(sent_at);
    let current = MetaRepo::get(conn, &key)?
        .and_then(|raw| raw.parse::<i64>().ok())
        .map(stored_order);
    let next = current.map_or(sent_at, |current| current.max(sent_at));
    MetaRepo::set(conn, &key, &next.to_string())?;
    Ok(())
}

/// True when this message is older than the newest stored file. Both values
/// are Discord message orders: a participant message id, or a host barrier
/// above every message that the bot had received. When a host insert has no
/// received message, its barrier follows the host clock, so a host clock
/// ahead of Discord can reject a newer link until the first message arrives
/// (the documented tradeoff, R11). A missing message order (a test id) is
/// accepted.
fn source_is_older(sent_at: Option<i64>, latest: Option<i64>) -> bool {
    sent_at.is_some_and(|sent_at| latest.is_some_and(|latest| sent_at < latest))
}

/// [`source_is_older`] against the stored source of one track. The submit
/// transaction calls it under the write lock, so a host add that commits
/// during preparation cannot be replaced by an older file (R11).
pub(crate) fn source_is_older_in(
    conn: &swap_db::Connection,
    event_id: &str,
    track_code: &str,
    sent_at: Option<i64>,
) -> Result<bool, EngineError> {
    Ok(source_is_older(
        sent_at,
        latest_file_source(conn, event_id, track_code)?,
    ))
}

/// The send time of a Discord message in UTC milliseconds, from its
/// snowflake id. Message ids are ordered by this value with no host clock in
/// the comparison.
pub(crate) fn message_sent_at_ms(message_id: &str) -> Option<i64> {
    let id = message_id.parse::<u64>().ok()?;
    Some((id >> 22) as i64 + DISCORD_EPOCH_MS)
}

/// The send time of a Discord message in UTC seconds, from its snowflake id.
/// A test id that is not numeric has no send time.
pub(crate) fn message_sent_at(message_id: &str) -> Option<i64> {
    Some(message_sent_at_ms(message_id)? / 1_000)
}

/// The name a join stores. The Discord user ID is the identity key and never a
/// name (MSW-151): without a Discord name, a stored real name stays, else the
/// host sees a neutral placeholder.
/// The names that one message gives for its author: the Discord display name
/// (or the user name when the person has no display name) and the user name.
#[derive(Debug, Clone, Copy)]
struct Author<'a> {
    name: Option<&'a str>,
    handle: Option<&'a str>,
}

impl Author<'_> {
    /// Every name of the author, for the scrub guard (D-108).
    fn names(self) -> Vec<String> {
        [self.name, self.handle]
            .into_iter()
            .flatten()
            .map(str::to_string)
            .collect()
    }
}

fn display_name(
    db: &swap_db::Db,
    event_id: &str,
    author_name: Option<&str>,
    participant: Option<&swap_db::ParticipantRecord>,
) -> Result<String, String> {
    if let Some(name) = author_name.map(str::trim).filter(|name| !name.is_empty()) {
        return Ok(name.to_string());
    }
    if let Some(participant) =
        participant.filter(|participant| participant.display_name != participant.user_id)
    {
        return Ok(participant.display_name.clone());
    }
    // A unique neutral name, so the host can tell people apart.
    let next = swap_db::ParticipantRepo::list_for_event(db.conn(), event_id)
        .map_err(|error| error.to_string())?
        .iter()
        .filter_map(|participant| {
            participant
                .display_name
                .strip_prefix(UNNAMED_PARTICIPANT)?
                .trim()
                .parse::<u32>()
                .ok()
        })
        .max()
        .unwrap_or(0)
        + 1;
    Ok(format!("{UNNAMED_PARTICIPANT} {next}"))
}

const UNNAMED_PARTICIPANT: &str = "Unnamed participant";

/// D-122: a hint for a text DM or a thread message comes at most once a day.
const HINT_EVERY_SECS: i64 = 24 * 60 * 60;

/// The text of an older status message after a newer one is sent (R3 S2).
const STATUS_RETIRED: &str = "See the newer status below.";

fn terminal_join(error: &EngineError) -> bool {
    matches!(
        error,
        EngineError::AlreadySeeded
            | EngineError::ParticipantLeft
            | EngineError::ParticipantRemoved
            | EngineError::SeedRoundClosed
            | EngineError::SeedDeadlinePassed
            | EngineError::SeedRoundNotOpen
            | EngineError::WrongEventState { .. }
            | EngineError::WrongTrackFormat { .. }
            | EngineError::File(_)
            | EngineError::Prepare(_)
            | EngineError::Settings(_)
    )
}

/// The retry line for a failure that can work when the person sends the file
/// again. A terminal refusal never uses it (MSW-268).
const SEED_NOT_STORED_RETRY: &str =
    "The seed was not stored. Please send the file again or ask the host.";

/// A misconfigured event refused the file, so the file is not the cause (F6).
const SEED_SETTINGS_BLOCKED: &str =
    "The event settings blocked that file, so your seed was not stored. The host can fix it.";

/// The same for an edit (S8): an edit is not a seed.
const EDIT_SETTINGS_BLOCKED: &str =
    "The event settings blocked that file, so it was not stored. The host can fix it.";

/// S8: a seed that could not be stored for a reason the person cannot fix,
/// such as a disk or database error.
const SEED_NOT_STORED: &str = "The bot could not store your seed. Send it again in a few minutes. If it fails again, tell the host.";

/// A closed Round 1 is terminal. Sending the file again can never work, so
/// the sentence names the fact and the one person who can change it.
fn seed_round_closed(queue: bool) -> String {
    format!(
        "{}, so this file was not stored. Ask the host if you need to change your track.",
        crate::copy::first_step_closed(queue)
    )
}

/// A seeded person sends a fix after the first deadline while Round 1 is
/// still open (R3 M3). The first file stays.
fn seed_deadline_passed(queue: bool) -> String {
    format!(
        "The {} passed, so this file was not stored. Your first file stays. Ask the host if you must change it.",
        crate::copy::first_deadline(queue)
    )
}

fn seed_round_not_open(queue: bool) -> &'static str {
    if queue {
        "Joining has not opened yet, so this file was not stored. The bot tells you here when it opens."
    } else {
        "Round 1 has not started yet, so this file was not stored. The bot tells you here when it starts."
    }
}

/// The scrub cannot remove Ogg tags safely, so the app refuses Ogg (MSW-182).
/// The default event takes WAV, FLAC and MP3; another event names its own
/// formats (S8).
#[cfg(test)]
const OGG_REFUSED: &str = "Ogg files are not accepted. Send WAV, FLAC or MP3 instead.";

fn ogg_refused(settings: &EventSettings) -> String {
    let extensions = settings.track_extensions();
    let audio = ["wav", "flac", "mp3"];
    if audio
        .iter()
        .all(|format| extensions.iter().any(|extension| extension == format))
    {
        return "Ogg files are not accepted. Send WAV, FLAC or MP3 instead.".to_string();
    }
    format!(
        "Ogg files are not accepted. Send {} instead.",
        crate::copy::format_list(&extensions)
    )
}

/// A zip is only for the starter pack, never a seed or an edit (MSW-182).
const ZIP_REFUSED: &str = "Send the track file itself, not a zip.";

/// One refused seed: the reason for the person, the fix for the host, and a
/// stable code for the dedupe key (MSW-200, MSW-258).
struct SeedRefusal {
    code: &'static str,
    message: String,
    fix: String,
}

/// The name of a detected file kind in one sentence. The article is part of
/// the label, so the type mismatch reads with correct grammar.
fn kind_label(kind: swap_files::FileKind) -> &'static str {
    use swap_files::FileKind;
    match kind {
        FileKind::It => "an IT module",
        FileKind::Mptm => "an MPTM module",
        FileKind::Xm => "an XM module",
        FileKind::Mod => "a MOD module",
        FileKind::S3m => "an S3M module",
        FileKind::Mtm => "an MTM module",
        FileKind::SixSixNine => "a 669 module",
        FileKind::Far => "a FAR module",
        FileKind::Wav => "a WAV audio file",
        FileKind::Flac => "a FLAC audio file",
        FileKind::Mp3 => "an MP3 audio file",
        FileKind::Ogg => "an Ogg audio file",
        FileKind::Zip => "a zip archive",
        FileKind::Unknown => "an unknown file",
    }
}

/// The result of one file download.
enum Download {
    /// The bytes and the file name for the intake.
    File(Vec<u8>, String),
    /// A link the bot refuses. The text tells the person how to fix it.
    Refused(String),
    /// A transport failure on a Discord attachment. The caller retries.
    Failed(String),
}

/// The audit code and the participant text for a refused link (D-120).
/// True when downloaded bytes are a web page: a login or share page.
fn looks_like_web_page(bytes: &[u8]) -> bool {
    let start: Vec<u8> = bytes
        .iter()
        .skip_while(|byte| byte.is_ascii_whitespace())
        .take(256)
        .map(u8::to_ascii_lowercase)
        .collect();
    start.starts_with(b"<!doctype html")
        || start.starts_with(b"<html")
        || (start.starts_with(b"<") && start.windows(5).any(|window| window == b"<html"))
}

/// True while the event can still take a file from a participant.
fn event_takes_files(conn: &swap_db::Connection, event_id: &str) -> Result<bool, String> {
    Ok(EventRepo::get(conn, event_id)
        .map_err(|error| error.to_string())?
        .is_some_and(|event| {
            matches!(
                event.state,
                swap_core::EventState::Signup
                    | swap_core::EventState::ScheduleReview
                    | swap_core::EventState::Active
                    | swap_core::EventState::Paused
            )
        }))
}

fn link_refusal_copy(error: &AttachmentError, max_bytes: u64) -> (&'static str, String) {
    use swap_discord::LinkRefusal;
    match error {
        AttachmentError::Link(LinkRefusal::NotHttps) => {
            ("not_https", crate::copy::LINK_NOT_HTTPS.to_string())
        }
        AttachmentError::Link(LinkRefusal::Discord) => {
            ("discord_link", crate::copy::LINK_DISCORD.to_string())
        }
        AttachmentError::Link(LinkRefusal::PrivateAddress) => {
            ("private_address", crate::copy::LINK_PRIVATE.to_string())
        }
        AttachmentError::TooManyRedirects => (
            "too_many_redirects",
            crate::copy::LINK_REDIRECTS.to_string(),
        ),
        AttachmentError::WebPage => ("web_page", crate::copy::LINK_WEB_PAGE.to_string()),
        AttachmentError::TooLarge => ("too_large", crate::copy::link_too_large(max_bytes)),
        AttachmentError::InvalidUrl | AttachmentError::Transport(_) => {
            ("failed", crate::copy::LINK_FAILED.to_string())
        }
    }
}

fn kind_extension(kind: swap_files::FileKind) -> &'static str {
    use swap_files::FileKind;
    match kind {
        FileKind::It => "it",
        FileKind::Mptm => "mptm",
        FileKind::Xm => "xm",
        FileKind::Mod => "mod",
        FileKind::S3m => "s3m",
        FileKind::Mtm => "mtm",
        FileKind::SixSixNine => "669",
        FileKind::Far => "far",
        FileKind::Wav => "wav",
        FileKind::Flac => "flac",
        FileKind::Mp3 => "mp3",
        FileKind::Ogg => "ogg",
        FileKind::Zip => "zip",
        FileKind::Unknown => "",
    }
}

fn refused_kind_refusal(
    kind: swap_files::FileKind,
    settings: &EventSettings,
) -> Option<SeedRefusal> {
    use swap_files::FileKind;
    let (code, message, fix) = match kind {
        FileKind::Ogg => (
            "ogg",
            ogg_refused(settings),
            "Ask them for a WAV, FLAC, or MP3 file.".to_string(),
        ),
        FileKind::Zip => (
            "zip",
            ZIP_REFUSED.to_string(),
            "Ask them to send the module file itself, not a zip.".to_string(),
        ),
        _ => return None,
    };
    Some(SeedRefusal { code, message, fix })
}

/// The reason and the one change for a refused seed. The participant copy
/// comes from `crate::copy`; the guard there and in swap-e2e proves it names
/// the cause (MSW-200).
fn seed_refusal(error: &EngineError, settings: &EventSettings) -> Option<SeedRefusal> {
    use swap_files::{FileError, PrepareError, RenderError, ScrubError};

    if let EngineError::Prepare(PrepareError::Scrub(ScrubError::Unsupported(kind))) = error
        && let Some(refusal) = refused_kind_refusal(*kind, settings)
    {
        return Some(refusal);
    }
    let refusal = |code: &'static str, message: String, fix: &str| SeedRefusal {
        code,
        message,
        fix: fix.to_string(),
    };
    match error {
        EngineError::File(FileError::Empty) => Some(refusal(
            "empty",
            crate::copy::seed_refused_empty(),
            "Ask them to export the track again.",
        )),
        EngineError::File(FileError::TooLarge { size, max }) => Some(refusal(
            "too_large",
            crate::copy::seed_refused_too_large(*size, *max),
            "Ask them for a smaller export, or raise the event's file limit.",
        )),
        EngineError::File(FileError::MissingExtension) => Some(refusal(
            "no_extension",
            crate::copy::seed_refused_no_extension(&settings.track_extensions()),
            "Ask them to send the track with its normal extension.",
        )),
        EngineError::File(FileError::UnsupportedExtension(extension)) => Some(refusal(
            "extension",
            crate::copy::seed_refused_extension(extension, &settings.track_extensions()),
            &format!(
                "Ask them to export the track as {}.",
                crate::copy::format_list(&settings.track_extensions())
            ),
        )),
        EngineError::WrongTrackFormat {
            required,
            submitted,
        } => Some(refusal(
            "format",
            crate::copy::seed_refused_extension(submitted, std::slice::from_ref(required)),
            &format!("Ask them to export the track as .{required}."),
        )),
        EngineError::File(FileError::UnknownType) => Some(refusal(
            "unknown",
            crate::copy::seed_refused_unknown(),
            "Ask them to export the track from their tracker again.",
        )),
        EngineError::File(FileError::TypeMismatch {
            extension,
            detected,
        }) => {
            if let Some(refusal) = refused_kind_refusal(*detected, settings) {
                return Some(refusal);
            }
            let target = kind_extension(*detected);
            Some(refusal(
                "mismatch",
                crate::copy::seed_refused_mismatch(
                    extension,
                    kind_label(*detected),
                    target,
                    &settings.track_extensions(),
                ),
                &format!("Ask them to rename or re-export the file as .{target}."),
            ))
        }
        EngineError::File(FileError::InvalidName) => Some(refusal(
            "name",
            crate::copy::seed_refused_name(),
            "Ask them to rename the file.",
        )),
        EngineError::File(FileError::UnsafeArchive(_)) => Some(refusal(
            "archive",
            crate::copy::seed_refused_archive(),
            "Ask them to send the track file itself, not a zip.",
        )),
        EngineError::Prepare(PrepareError::Scrub(
            ScrubError::Malformed | ScrubError::OutOfBounds,
        )) => Some(refusal(
            "unreadable",
            crate::copy::seed_refused_unreadable(),
            "Ask them to export the track again.",
        )),
        EngineError::Prepare(PrepareError::AudioChanged) => Some(refusal(
            "tags",
            crate::copy::seed_refused_tags(),
            "Ask them to export the track again.",
        )),
        EngineError::Prepare(PrepareError::Render(
            RenderError::Unavailable(_)
            | RenderError::Timeout
            | RenderError::Failed(_)
            | RenderError::InvalidWav
            | RenderError::InvalidExtension
            | RenderError::Io(_),
        )) => Some(refusal(
            "audio",
            crate::copy::seed_refused_audio(),
            "Ask them to export the track again.",
        )),
        _ => None,
    }
}

fn join_message(error: &EngineError, settings: &EventSettings) -> String {
    if let Some(refusal) = seed_refusal(error, settings) {
        return refusal.message;
    }
    match error {
        EngineError::AlreadySeeded => "You already sent a seed.".to_string(),
        EngineError::ParticipantLeft => crate::copy::LEFT_RESTORE_NO_BUTTON.to_string(),
        EngineError::ParticipantRemoved => crate::leave::REMOVED_REPLY.to_string(),
        EngineError::SeedRoundClosed | EngineError::WrongEventState { .. } => {
            seed_round_closed(settings.mode == crate::settings::Mode::Queue)
        }
        EngineError::SeedRoundNotOpen => {
            seed_round_not_open(settings.mode == crate::settings::Mode::Queue).to_string()
        }
        // R3 M3: Round 1 is still open; only its deadline passed.
        EngineError::SeedDeadlinePassed => {
            seed_deadline_passed(settings.mode == crate::settings::Mode::Queue)
        }
        // The event settings refused the file, so the file is not the cause.
        EngineError::Settings(_) => SEED_SETTINGS_BLOCKED.to_string(),
        // Every file reason is in `seed_refusal`. Anything else is a storage
        // failure: a retry can work, and the host can look at it.
        _ => SEED_NOT_STORED.to_string(),
    }
}

fn permanent_backfill_error(error: &DiscordError) -> bool {
    matches!(
        error,
        DiscordError::DmClosed
            | DiscordError::NoMutualGuild
            | DiscordError::UnknownUser
            | DiscordError::MissingAccess
    )
}

fn terminal_submit(error: &EngineError) -> bool {
    matches!(
        error,
        EngineError::NoActiveAssignment
            | EngineError::FormatChange { .. }
            | EngineError::WrongTrackFormat { .. }
            | EngineError::File(_)
            | EngineError::Prepare(_)
            | EngineError::OfferExpired
            | EngineError::WrongAssignmentState(_)
            | EngineError::DeadlinePassed
            | EngineError::TurnMovedOn(_)
    )
}

fn title_message(error: &EngineError) -> String {
    crate::engine::title_error_text(error)
}

fn extension_message(error: &EngineError) -> String {
    match error {
        EngineError::NoActiveAssignment => {
            "You have no claimed track to extend. Claim an offer first.".to_string()
        }
        EngineError::InvalidExtensionHours => {
            "The extension request was not valid. Press Extend on your card.".to_string()
        }
        _ => "The extension request failed. Try again or ask the host.".to_string(),
    }
}

fn terminal_claim(error: &EngineError) -> bool {
    matches!(
        error,
        EngineError::OfferExpired
            | EngineError::WrongAssignmentState(_)
            | EngineError::NotAssignmentOwner
            | EngineError::AssignmentNotFound(_)
            | EngineError::NoActiveAssignment
    )
}

/// The edit path reads the same sentence as the seed path for every file
/// reason (F2). A reason that is not about the file keeps its own sentence.
fn submit_message(error: &EngineError, settings: &EventSettings) -> String {
    if let Some(refusal) = seed_refusal(error, settings) {
        return refusal.message;
    }
    match error {
        // The turn ended, for example after the host marked it missed.
        EngineError::NoActiveAssignment => {
            "You hold no track that takes a file now, so this file was not stored. /swap status in the event server shows your turns.".to_string()
        }
        EngineError::FormatChange { current, submitted } => {
            format!("Keep the same file format. This track uses .{current}, not .{submitted}.")
        }
        EngineError::WrongTrackFormat {
            required,
            submitted,
        } => crate::copy::seed_refused_extension(submitted, std::slice::from_ref(required)),
        EngineError::OfferExpired => {
            "This offer ended. Check /swap status in the event server.".to_string()
        }
        EngineError::DeadlinePassed => {
            "The deadline for this track passed, so this file was not stored. The file you sent before still counts."
                .to_string()
        }
        // R3 M1: the next holder edits the stored file.
        EngineError::TurnMovedOn(turn) => crate::copy::turn_moved_on(*turn),
        EngineError::WrongAssignmentState(_) => {
            "That track cannot take a file now. Check your track card for what you hold."
                .to_string()
        }
        EngineError::Settings(_) => EDIT_SETTINGS_BLOCKED.to_string(),
        // Every file reason is in `seed_refusal`. Anything else is a storage
        // failure (S8): a retry can work, and the host can look at it.
        _ => EDIT_NOT_STORED.to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
fn status_text(
    view: &crate::ParticipantScheduleView,
    state: swap_core::EventState,
    seed_open: bool,
    queue: bool,
    queue_phase: Option<crate::engine::QueuePhase>,
    shift: i64,
    limit: u32,
    cap_is_set: bool,
) -> String {
    // The queue cap counts claims, so the line does too. A fill-in or late
    // seed can claim one more than the printed cap, so the cap is a base.
    let edits = if queue {
        view.seen as u32
    } else {
        view.edited as u32
    };
    let verb = if queue { "claimed" } else { "edited" };
    let plural = if edits == 1 { "" } else { "s" };
    let limit_plural = if limit == 1 { "" } else { "s" };
    let limit_line = if queue && !cap_is_set {
        // The queue adds a claim for a late joiner, so one number would lie.
        "Your track limit follows the tracks in the queue.".to_string()
    } else if queue {
        // A late joiner or fill-in can claim one more than the host cap.
        format!("Your track limit is at least {limit} track{limit_plural}.")
    } else {
        format!("Your track limit is {limit} track{limit_plural}.")
    };
    let mut content = format!("You have {verb} {edits} track{plural}. {limit_line}");
    // D-126: a paused event says so before any deadline.
    if state == swap_core::EventState::Paused {
        content.push_str(" The swap is paused now. Deadlines wait.");
    }
    // MSW-299: the screen that answers "what now" says the readiness and the
    // wait, in the order that the person needs them.
    if view.readiness == swap_core::Readiness::Paused {
        content
            .push_str(" Your offers are paused. Press Resume offers on your track card or below.");
    }
    let working = view.own.iter().any(|turn| {
        matches!(
            turn.status,
            swap_core::AssignmentStatus::Claimed | swap_core::AssignmentStatus::Overdue
        )
    });
    if view.current_offer.is_none() && !working && view.readiness != swap_core::Readiness::Paused {
        if seed_open {
            // D-124: a paused signup keeps the seed ask and its deadline.
            content.push_str(if queue {
                " Joining is open."
            } else {
                " Round 1 is open."
            });
        } else {
            match state {
                // Nothing has opened yet: say so, like the join answer does.
                swap_core::EventState::Draft => {
                    content.push_str(if queue {
                        " Joining has not opened yet. The bot tells you here when it opens."
                    } else {
                        " Round 1 has not started yet. The bot tells you here when it starts."
                    });
                }
                swap_core::EventState::ScheduleReview if queue => {
                    content.push_str(" Joining is closed. The host starts the queue soon.");
                }
                swap_core::EventState::ScheduleReview => {
                    content.push_str(" The host is building the schedule.");
                }
                // S4: the queue has no plan, so an offer never names one.
                _ if queue => match queue_phase {
                    Some(crate::engine::QueuePhase::Stopped)
                    | Some(crate::engine::QueuePhase::Done) => {
                        content.push_str(" No track is yours now.")
                    }
                    _ => content.push_str(
                        " No track is yours now. The next offer arrives here when the queue has a track for you and you have claims left.",
                    ),
                },
                _ => content.push_str(
                    " No track is yours now. The next offer arrives here if there is one.",
                ),
            }
        }
    }
    if let Some(offer) = &view.current_offer {
        content.push_str(" You have an open offer");
        match offer.due_at {
            Some(due) => content.push_str(&format!(". Claim it by <t:{}:f>.", due + shift)),
            None => content.push('.'),
        }
    }
    // D-125: the stopped or finished line is always visible, even while the
    // person holds a turn or an offer (R7 participant S6).
    if queue
        && let Some(phase) = queue_phase
        && phase != crate::engine::QueuePhase::Running
    {
        content.push(' ');
        content.push_str(crate::copy::queue_phase_text(phase, ""));
    }
    content.push('\n');
    // D-113: a line names the turn, never the track code. The queue number is
    // the same number that every message uses (R7 participant S10).
    // Keep the newest turns: the cap below cuts from the end, and the current
    // turn is the answer to "what now".
    let own_start = view.own.len().saturating_sub(20);
    for turn in view.own.iter().skip(own_start) {
        if queue && turn.status == swap_core::AssignmentStatus::SkippedBeforeClaim {
            content.push_str("You passed on an offer.\n");
            continue;
        }
        let name = if queue {
            crate::copy::TurnName::Turn(turn.turn_no.unwrap_or(1))
        } else {
            crate::copy::TurnName::Round(turn.round_no)
        };
        let state = match turn.status {
            swap_core::AssignmentStatus::Submitted => "done".to_string(),
            swap_core::AssignmentStatus::Claimed | swap_core::AssignmentStatus::Overdue => {
                match turn.due_at {
                    Some(due) => format!("working, due <t:{}:f>", due + shift),
                    None => "working".to_string(),
                }
            }
            swap_core::AssignmentStatus::SkippedBeforeClaim
            | swap_core::AssignmentStatus::SkippedAfterClaim => "skipped".to_string(),
            // An open offer is on the first line. An expired, revoked, or
            // replaced turn was never the participant's work.
            _ => continue,
        };
        let mut line = name.your_start();
        line.push_str(&format!(": {state}\n"));
        content.push_str(&line);
    }
    if own_start > 0 {
        content.push_str("Earlier turns are not shown here.\n");
    }
    for turn in &view.future {
        content.push_str(&format!("Round {}: planned\n", turn.round_no));
    }
    if let Some(history) = &view.queue_history {
        // D-125: the open schedule shows the live edit history of a queue.
        // "Track N" is a stable position, never a code.
        content.push_str("\nWho edited what so far:\n");
        for track in history.iter().take(30) {
            if track.editors.is_empty() {
                content.push_str(&format!("- Track {}: no edits yet\n", track.track_no));
            } else {
                content.push_str(&format!(
                    "- Track {}: {}\n",
                    track.track_no,
                    track.editors.join(" → ")
                ));
            }
        }
        if history.len() > 30 {
            content.push_str("Ask the host for the full list.\n");
        }
    }
    if view.open
        && let Some(full) = &view.full
    {
        // The host chose the open schedule (D-114): one line per track with
        // its editors in round order. No code, seed owner, title, or comment.
        let mut tracks: Vec<(&str, Vec<&crate::engine::ParticipantCell>)> = Vec::new();
        for cell in full {
            match tracks.iter_mut().find(|(code, _)| *code == cell.track_code) {
                Some((_, cells)) => cells.push(cell),
                None => tracks.push((&cell.track_code, vec![cell])),
            }
        }
        content.push_str("\nWho edits what, one track per line:\n");
        for (_, cells) in tracks.iter_mut().take(30) {
            cells.sort_by_key(|cell| cell.round_no);
            let path: Vec<String> = cells
                .iter()
                .map(|cell| format!("R{} {}", cell.round_no, cell.participant_name))
                .collect();
            content.push_str(&format!("- {}\n", path.join(" → ")));
        }
        if tracks.len() > 30 {
            content.push_str("Ask the host for the full list.\n");
        }
    }
    cap_status(content)
}

/// Discord reads 2,000 characters. A status DM stays under this budget, so a
/// large event still delivers, and the tail says where the rest is.
const STATUS_LIMIT: usize = 1_800;

fn cap_status(content: String) -> String {
    if content.chars().count() <= STATUS_LIMIT {
        return content;
    }
    let note = "Ask the host for the full list.";
    let keep = STATUS_LIMIT.saturating_sub(note.chars().count() + 1);
    let mut kept: String = content.chars().take(keep).collect();
    // Cut between lines, never through a name or a turn.
    if let Some(at) = kept.rfind('\n') {
        kept.truncate(at);
    }
    kept.push('\n');
    kept.push_str(note);
    kept
}

fn claim_message(error: &EngineError) -> String {
    match error {
        EngineError::OfferExpired => "The offer expired.".to_string(),
        EngineError::NotAssignmentOwner | EngineError::AssignmentNotFound(_) => {
            "That offer does not belong to you.".to_string()
        }
        EngineError::WrongAssignmentState(_) => "That offer is no longer open.".to_string(),
        _ => "The claim failed. Try again or ask the host.".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snowflake(seconds: i64) -> String {
        ((((seconds * 1000) - DISCORD_EPOCH_MS) as u64) << 22).to_string()
    }

    // R6 participant M4: a thread link downloads off the serial queue, like
    // a DM link.
    // scenario: A thread link downloads off the serial queue
    #[test]
    fn a_thread_link_takes_the_off_queue_path() {
        let link = swap_discord::DmAttachment::link("https://files.example.com/edit.it");
        let file = swap_discord::DmAttachment {
            id: "a1".to_string(),
            filename: "edit.it".to_string(),
            size: 10,
            url: "https://cdn.example/edit.it".to_string(),
        };
        for event in [
            InboundEvent::DmAttachment {
                user_id: swap_discord::DiscordUserId::new("u1"),
                channel_id: swap_discord::DiscordChannelId::new("dm"),
                message_id: swap_discord::MessageId::new("m1"),
                author_name: None,
                author_handle: None,
                attachment: link.clone(),
            },
            InboundEvent::ThreadAttachment {
                user_id: swap_discord::DiscordUserId::new("u1"),
                channel_id: swap_discord::DiscordChannelId::new("thread"),
                message_id: swap_discord::MessageId::new("m2"),
                author_name: None,
                author_handle: None,
                attachment: link,
            },
        ] {
            assert!(is_link_event(&event));
        }
        let file = InboundEvent::ThreadAttachment {
            user_id: swap_discord::DiscordUserId::new("u1"),
            channel_id: swap_discord::DiscordChannelId::new("thread"),
            message_id: swap_discord::MessageId::new("m3"),
            author_name: None,
            author_handle: None,
            attachment: file,
        };
        assert!(!is_link_event(&file));
    }

    #[test]
    fn a_message_from_before_the_claim_is_not_current() {
        let claimed_at = 1_700_000_000;
        assert!(!message_is_current(
            &snowflake(claimed_at - crate::clock::CLOCK_SKEW_SECS - 1),
            claimed_at
        ));
        assert!(message_is_current(
            &snowflake(claimed_at - crate::clock::CLOCK_SKEW_SECS),
            claimed_at
        ));
        assert!(message_is_current(&snowflake(claimed_at), claimed_at));
        assert!(message_is_current(&snowflake(claimed_at + 100), claimed_at));
    }

    // scenario: A format change is refused
    #[test]
    fn a_format_change_tells_the_holder_to_keep_the_format() {
        let text = submit_message(
            &EngineError::FormatChange {
                current: "it".to_string(),
                submitted: "xm".to_string(),
            },
            &EventSettings::default(),
        );
        assert_eq!(
            text,
            "Keep the same file format. This track uses .it, not .xm."
        );
    }

    // scenario: A submitted turn cannot take a newer file after the track goes on
    #[test]
    fn a_file_after_the_track_moved_says_the_earlier_file_counts() {
        let error = EngineError::TurnMovedOn(crate::copy::TurnName::Turn(2));
        assert!(terminal_submit(&error));
        assert_eq!(
            submit_message(&error, &EventSettings::default()),
            "Your turn 2 already went on to the next person, so this file was not stored. The file you sent before counts."
        );
    }

    // scenario: An executable is blocked
    #[test]
    fn a_file_of_unknown_content_is_told_to_export_again() {
        let text = submit_message(
            &EngineError::File(swap_files::FileError::UnknownType),
            &EventSettings::default(),
        );
        assert_eq!(text, crate::copy::seed_refused_unknown());
        assert!(
            text.contains("Export the track from your tracker again"),
            "{text}"
        );
    }

    // scenario: A stalled audio render does not stop the app
    #[test]
    fn a_render_timeout_refuses_the_file_with_a_reason() {
        let error = EngineError::Prepare(swap_files::PrepareError::Render(
            swap_files::RenderError::Timeout,
        ));
        let settings = EventSettings::default();
        assert_eq!(
            submit_message(&error, &settings),
            crate::copy::seed_refused_audio()
        );
        assert_eq!(
            join_message(&error, &settings),
            crate::copy::seed_refused_audio()
        );
    }

    #[test]
    fn an_ogg_file_gets_a_plain_refusal() {
        let error = EngineError::Prepare(swap_files::PrepareError::Scrub(
            swap_files::ScrubError::Unsupported(swap_files::FileKind::Ogg),
        ));
        assert_eq!(join_message(&error, &EventSettings::default()), OGG_REFUSED);
        assert_eq!(
            submit_message(&error, &EventSettings::default()),
            OGG_REFUSED
        );
        assert_eq!(
            OGG_REFUSED,
            "Ogg files are not accepted. Send WAV, FLAC or MP3 instead."
        );
    }

    // scenario: A refusal names only what the event takes
    #[test]
    fn the_ogg_refusal_names_the_event_formats() {
        let error = EngineError::Prepare(swap_files::PrepareError::Scrub(
            swap_files::ScrubError::Unsupported(swap_files::FileKind::Ogg),
        ));
        let settings = EventSettings {
            allowed_extensions: vec!["it".to_string()],
            ..EventSettings::default()
        };
        assert_eq!(
            submit_message(&error, &settings),
            "Ogg files are not accepted. Send .it instead."
        );
    }

    // scenario: A storage failure on an edit does not blame the settings
    #[test]
    fn a_storage_failure_reads_right_for_a_seed_and_for_an_edit() {
        let error = EngineError::Store(swap_files::StoreError::InvalidHash);
        let settings = EventSettings::default();
        assert_eq!(submit_message(&error, &settings), EDIT_NOT_STORED);
        let seed = join_message(&error, &settings);
        assert!(seed.contains("could not store your seed"), "{seed}");
        assert!(!seed.contains("settings"), "{seed}");
        let closed = join_message(&EngineError::SeedRoundClosed, &settings);
        assert!(closed.starts_with("Round 1 is closed"), "{closed}");
        assert!(!closed.contains("replacement"), "{closed}");
    }

    #[test]
    fn a_zip_file_gets_a_plain_refusal() {
        let error = EngineError::Prepare(swap_files::PrepareError::Scrub(
            swap_files::ScrubError::Unsupported(swap_files::FileKind::Zip),
        ));
        assert_eq!(
            join_message(&error, &EventSettings::default()),
            "Send the track file itself, not a zip."
        );
        assert_eq!(
            submit_message(&error, &EventSettings::default()),
            "Send the track file itself, not a zip."
        );
    }

    // MSW-200: one sentence per validator reason, with the fact and the
    // change that fixes it. The old generic sentence is never used.
    #[test]
    fn a_refused_seed_names_the_reason_and_the_change() {
        use swap_files::{FileError, FileKind, PrepareError, RenderError, ScrubError};
        let settings = EventSettings::default();
        let cases = [
            (
                EngineError::File(FileError::Empty),
                "That file is empty. Export the track again and send the new file.",
            ),
            (
                EngineError::File(FileError::TooLarge {
                    size: 9_961_472,
                    max: 8_388_608,
                }),
                "That file is 9.5 MB. This event takes up to 8 MB. Send a smaller file, or ask the host to raise the limit.",
            ),
            (
                EngineError::File(FileError::MissingExtension),
                "That file name has no extension. Give it the extension your tracker uses, such as .it.",
            ),
            (
                EngineError::File(FileError::UnknownType),
                "The bot does not know that file type. Export the track from your tracker again and send the new file.",
            ),
            (
                EngineError::File(FileError::TypeMismatch {
                    extension: "it".to_string(),
                    detected: FileKind::Xm,
                }),
                "The file content is an XM module, but the name ends in .it. Export the track again as .xm, or rename the file to .xm.",
            ),
            (
                EngineError::File(FileError::InvalidName),
                "The bot cannot use that file name. Give the file a plain name, with no slash, and send it again.",
            ),
            (
                EngineError::File(FileError::UnsafeArchive("symlink entry".to_string())),
                "The bot could not open that zip. Send the track file itself, not a zip.",
            ),
            (
                EngineError::Prepare(PrepareError::Scrub(ScrubError::Malformed)),
                "The bot cannot read that file. Export the track again from your tracker and send it.",
            ),
            (
                EngineError::Prepare(PrepareError::Scrub(ScrubError::OutOfBounds)),
                "The bot cannot read that file. Export the track again from your tracker and send it.",
            ),
            (
                EngineError::Prepare(PrepareError::AudioChanged),
                "The bot cannot remove the tags from that file. Export the track again and send it.",
            ),
            (
                EngineError::Prepare(PrepareError::Render(RenderError::Timeout)),
                "The bot cannot check the audio in that file. Export it again and send the new file.",
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(join_message(&error, &settings), expected, "{error:?}");
        }
    }

    // F2: the edit path reused one vague sentence for seven reasons. Both
    // paths now read the same precise sentence for every file reason.
    #[test]
    fn a_refused_edit_names_the_reason_and_the_change() {
        use swap_files::{FileError, FileKind, PrepareError, RenderError, ScrubError};
        let settings = EventSettings::default();
        let errors = [
            EngineError::File(FileError::Empty),
            EngineError::File(FileError::TooLarge {
                size: 9_961_472,
                max: 8_388_608,
            }),
            EngineError::File(FileError::MissingExtension),
            EngineError::File(FileError::UnknownType),
            EngineError::File(FileError::TypeMismatch {
                extension: "it".to_string(),
                detected: FileKind::Xm,
            }),
            EngineError::File(FileError::InvalidName),
            EngineError::File(FileError::UnsafeArchive("symlink entry".to_string())),
            EngineError::Prepare(PrepareError::Scrub(ScrubError::Malformed)),
            EngineError::Prepare(PrepareError::AudioChanged),
            EngineError::Prepare(PrepareError::Render(RenderError::Timeout)),
        ];
        for error in errors {
            let text = submit_message(&error, &settings);
            assert_eq!(text, join_message(&error, &settings), "{error:?}");
            assert!(!text.contains("Check the file"), "{error:?}: {text}");
            assert!(!text.contains("The file was rejected"), "{error:?}: {text}");
        }
        let oversize = submit_message(
            &EngineError::File(FileError::TooLarge {
                size: 9_961_472,
                max: 8_388_608,
            }),
            &settings,
        );
        assert!(oversize.contains("9.5 MB"), "{oversize}");
        assert!(oversize.contains("8 MB"), "{oversize}");
        assert!(oversize.contains("raise the limit"), "{oversize}");
    }

    // F3: the rename advice must never name a format that the event refuses.
    #[test]
    fn a_renamed_wav_in_an_it_event_is_told_to_export_it_as_it() {
        use swap_files::{FileError, FileKind};
        let settings = EventSettings {
            allowed_extensions: vec!["it".to_string()],
            track_format: Some("it".to_string()),
            ..EventSettings::default()
        };
        let error = EngineError::File(FileError::TypeMismatch {
            extension: "it".to_string(),
            detected: FileKind::Wav,
        });
        let text = submit_message(&error, &settings);
        assert_eq!(
            text,
            "The file content is a WAV audio file, but this event takes .it. Export the track again as .it."
        );
        assert!(!text.contains(".wav"), "{text}");
    }

    // F6: a misconfigured event must not blame the file or the person.
    #[test]
    fn a_broken_event_setting_names_the_setting_and_not_the_file() {
        let settings = EventSettings::default();
        let error = EngineError::Settings(crate::settings::SettingsError::FileSize);
        assert!(terminal_join(&error));
        assert_eq!(
            join_message(&error, &settings),
            "The event settings blocked that file, so your seed was not stored. The host can fix it."
        );
        assert!(!join_message(&error, &settings).contains("rejected"));
    }

    // scenario: The track format blocks a forbidden type
    #[test]
    fn a_wrong_format_names_the_track_format() {
        let error = EngineError::WrongTrackFormat {
            required: "it".to_string(),
            submitted: "xm".to_string(),
        };
        let expected = "This event does not take .xm files. Send .it instead.";
        assert!(terminal_join(&error));
        assert!(terminal_submit(&error));
        assert_eq!(join_message(&error, &EventSettings::default()), expected);
        assert_eq!(submit_message(&error, &EventSettings::default()), expected);
    }

    #[test]
    fn a_refused_extension_names_the_formats_the_event_takes() {
        use swap_files::FileError;
        let settings = EventSettings::default();
        assert_eq!(
            join_message(
                &EngineError::File(FileError::UnsupportedExtension("ogg".to_string())),
                &settings
            ),
            "This event does not take .ogg files. Send .it, .mptm, .xm, .mod, .s3m, .mtm, .669, .wav, .flac or .mp3 instead."
        );
        let narrow = EventSettings {
            allowed_extensions: vec!["it".to_string(), "xm".to_string()],
            ..EventSettings::default()
        };
        assert_eq!(
            join_message(
                &EngineError::File(FileError::UnsupportedExtension("mod".to_string())),
                &narrow
            ),
            "This event does not take .mod files. Send .it or .xm instead."
        );
    }

    #[test]
    fn a_mismatch_of_ogg_or_zip_names_the_file_the_app_accepts() {
        use swap_files::{FileError, FileKind};
        let settings = EventSettings::default();
        assert_eq!(
            join_message(
                &EngineError::File(FileError::TypeMismatch {
                    extension: "mp3".to_string(),
                    detected: FileKind::Ogg,
                }),
                &settings
            ),
            OGG_REFUSED
        );
        assert_eq!(
            join_message(
                &EngineError::File(FileError::TypeMismatch {
                    extension: "it".to_string(),
                    detected: FileKind::Zip,
                }),
                &settings
            ),
            ZIP_REFUSED
        );
    }

    #[test]
    fn a_refused_seed_never_says_the_generic_line() {
        let settings = EventSettings::default();
        for error in [
            EngineError::File(swap_files::FileError::Empty),
            EngineError::File(swap_files::FileError::UnknownType),
            EngineError::Prepare(swap_files::PrepareError::AudioChanged),
        ] {
            let text = join_message(&error, &settings);
            assert!(!text.contains("not allowed"), "{text}");
            assert!(!text.contains("Check the format and size"), "{text}");
        }
    }

    // MSW-268: a terminal refusal never asks for the same file again. The
    // guard holds every terminal reason, so the generic retry line cannot
    // return.
    // scenario: A participant replaces a seed after the deadline
    #[test]
    fn a_terminal_seed_refusal_never_asks_for_the_file_again() {
        let settings = EventSettings::default();
        let terminal = [
            EngineError::SeedRoundClosed,
            EngineError::SeedDeadlinePassed,
            EngineError::SeedRoundNotOpen,
            EngineError::WrongEventState {
                action: "joining",
                state: swap_core::EventState::ScheduleReview,
                expected: "signup",
            },
            EngineError::AlreadySeeded,
            EngineError::ParticipantLeft,
            EngineError::File(swap_files::FileError::Empty),
            EngineError::File(swap_files::FileError::UnsupportedExtension(
                "ogg".to_string(),
            )),
            EngineError::Prepare(swap_files::PrepareError::AudioChanged),
            EngineError::WrongTrackFormat {
                required: "it".to_string(),
                submitted: "xm".to_string(),
            },
        ];
        for error in &terminal {
            assert!(terminal_join(error), "{error:?} is terminal");
            let text = join_message(error, &settings);
            assert_ne!(text, SEED_NOT_STORED_RETRY, "{error:?}");
            assert!(!text.contains("send the file again"), "{error:?}: {text}");
        }
        assert_eq!(
            join_message(&EngineError::SeedRoundClosed, &settings),
            "Round 1 is closed, so this file was not stored. Ask the host if you need to change your track."
        );
        // R3 M3: Round 1 is still open; the bot states that the deadline
        // passed and that the first seed stays.
        assert_eq!(
            join_message(&EngineError::SeedDeadlinePassed, &settings),
            "The Round 1 deadline passed, so this file was not stored. Your first file stays. Ask the host if you must change it."
        );
        let queue = EventSettings {
            mode: crate::settings::Mode::Queue,
            ..EventSettings::default()
        };
        assert!(
            join_message(&EngineError::SeedDeadlinePassed, &queue)
                .starts_with("The joining deadline passed")
        );
        assert_eq!(
            join_message(&EngineError::SeedRoundNotOpen, &settings),
            "Round 1 has not started yet, so this file was not stored. The bot tells you here when it starts."
        );
    }

    // scenario: A queue status reports a stopped or finished queue
    #[test]
    fn the_queue_status_reports_a_stopped_or_finished_queue() {
        let view = crate::ParticipantScheduleView {
            open: false,
            own: Vec::new(),
            future: Vec::new(),
            full: None,
            queue_history: None,
            seen: 0,
            edited: 0,
            days_remaining: 3,
            current_offer: None,
            readiness: swap_core::Readiness::Ready,
        };
        let stopped = status_text(
            &view,
            swap_core::EventState::Active,
            false,
            true,
            Some(crate::engine::QueuePhase::Stopped),
            0,
            4,
            true,
        );
        assert!(stopped.contains("The host stopped the queue"), "{stopped}");
        assert!(!stopped.contains("next offer arrives"), "{stopped}");
        let done = status_text(
            &view,
            swap_core::EventState::Active,
            false,
            true,
            Some(crate::engine::QueuePhase::Done),
            0,
            4,
            true,
        );
        assert!(done.contains("The queue is finished"), "{done}");
        let mut paused = view;
        paused.readiness = swap_core::Readiness::Paused;
        let paused = status_text(
            &paused,
            swap_core::EventState::Active,
            false,
            true,
            Some(crate::engine::QueuePhase::Stopped),
            0,
            4,
            true,
        );
        assert!(paused.contains("The host stopped the queue"), "{paused}");
    }

    // scenario: A paused participant reads the state and the way back
    #[test]
    fn the_status_names_a_pause_and_the_resume_command() {
        let view = crate::ParticipantScheduleView {
            open: false,
            own: Vec::new(),
            future: Vec::new(),
            full: None,
            queue_history: None,
            seen: 0,
            edited: 0,
            days_remaining: 3,
            current_offer: None,
            readiness: swap_core::Readiness::Paused,
        };
        let text = status_text(
            &view,
            swap_core::EventState::Active,
            false,
            false,
            None,
            0,
            4,
            true,
        );
        assert!(text.contains("Your offers are paused."), "{text}");
        assert!(text.contains("Resume offers"), "{text}");
        assert!(!text.contains("strike"), "{text}");
    }

    // R3 S5: a pass before a claim has no turn number, so no two lines
    // share one.
    // scenario: The queue status names each turn once
    #[test]
    fn the_queue_status_never_repeats_a_turn_number() {
        let turn = |status, round_no, turn_no| crate::ParticipantTurn {
            round_no,
            track_code: "T".to_string(),
            status,
            due_at: None,
            turn_no,
        };
        let view = crate::ParticipantScheduleView {
            open: false,
            own: vec![
                turn(swap_core::AssignmentStatus::SkippedBeforeClaim, 2, None),
                turn(swap_core::AssignmentStatus::Submitted, 3, Some(1)),
                turn(swap_core::AssignmentStatus::Claimed, 4, Some(2)),
            ],
            future: Vec::new(),
            full: None,
            queue_history: None,
            seen: 0,
            edited: 1,
            days_remaining: 3,
            current_offer: None,
            readiness: swap_core::Readiness::Ready,
        };
        let text = status_text(
            &view,
            swap_core::EventState::Active,
            false,
            true,
            None,
            0,
            4,
            true,
        );
        assert!(text.contains("You passed on an offer.\n"), "{text}");
        assert!(text.contains("Your turn 1: done\n"), "{text}");
        assert!(text.contains("Your turn 2: working\n"), "{text}");
        assert_eq!(text.matches("Your turn 1").count(), 1, "{text}");
    }

    #[test]
    fn a_long_status_stays_under_the_discord_limit() {
        let view = crate::ParticipantScheduleView {
            open: true,
            own: Vec::new(),
            future: Vec::new(),
            full: Some(
                (0..30)
                    .flat_map(|track| {
                        (0..10).map(move |round| crate::engine::ParticipantCell {
                            round_no: round + 2,
                            track_code: format!("S{track:04}"),
                            participant_name: "A participant with a long name".to_string(),
                        })
                    })
                    .collect(),
            ),
            queue_history: None,
            seen: 0,
            edited: 0,
            days_remaining: 3,
            current_offer: None,
            readiness: swap_core::Readiness::Ready,
        };
        let text = status_text(
            &view,
            swap_core::EventState::Active,
            false,
            false,
            None,
            0,
            4,
            true,
        );
        assert!(text.chars().count() <= 1_800, "{}", text.chars().count());
        assert!(text.ends_with("Ask the host for the full list."), "{text}");
    }

    // scenario: The help names the status and the resume commands
    #[test]
    fn the_help_names_the_two_commands_that_answer_a_miss() {
        assert!(HELP_TEXT.contains("/swap status"), "{HELP_TEXT}");
        assert!(HELP_TEXT.contains("/swap resume"), "{HELP_TEXT}");
        assert!(HELP_TEXT.contains("/swap leave"), "{HELP_TEXT}");
    }

    // scenario: The help explains pause offers, step in, and a second account
    #[test]
    fn the_help_explains_offers_step_in_and_a_second_account() {
        assert!(
            HELP_TEXT.contains("Pause offers stops new offers"),
            "{HELP_TEXT}"
        );
        assert!(HELP_TEXT.contains("Press Resume offers"), "{HELP_TEXT}");
        assert!(HELP_TEXT.contains(crate::copy::STEP_IN_HINT), "{HELP_TEXT}");
        assert!(
            HELP_TEXT.contains("A second account counts as you only after the host links it."),
            "{HELP_TEXT}"
        );
    }

    #[test]
    fn a_non_snowflake_test_id_is_current() {
        assert!(message_is_current("m-backfill", 2_000));
    }
}
