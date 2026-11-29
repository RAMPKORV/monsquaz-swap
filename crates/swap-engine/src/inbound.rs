//! Inbound Discord handler for the classic delivery loop.
//!
//! The handler downloads attachments immediately and submits them through the
//! engine. It wakes the outbox dispatcher after each event. It never stores or
//! forwards the Discord CDN URL.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::{Notify, mpsc, watch};

use async_trait::async_trait;
use swap_core::RoundStatus;
use swap_db::{
    AssignmentRepo, AuditRepo, Db, DmCursorRepo, EventRepo, PackRepo, ProcessedAttachmentRepo,
    RoundRepo,
};
use swap_discord::{
    Action, AttachmentFetcher, Button, ButtonStyle, CustomId, DiscordChannelId, DiscordError,
    DiscordPort, DiscordUserId, DmAttachment, InboundEvent, InboundHandler, InteractionRef,
    InteractionReply, MessageId,
};
use swap_files::BlobStore;

use crate::clock::Clock;
use crate::delivery::{DeliveryReport, DeliveryWorker, PendingDelivery, enqueue_pending};
use crate::engine::{
    EngineError, JoinRequest, SubmissionSource, SubmitRequest, claim, join_with_seed,
    participant_schedule, set_participant_ready, signup, skip, submit_attachment,
};
use crate::leave::{
    LEAVE_WARNING, LeaveActor, RestoreAnswer, answer_restore, leave_confirm_expired,
    leave_confirm_token, leave_event,
};
use crate::prepare::DeliveryPreparer;
use crate::queues::QueueRegistry;
use crate::settings::{EventSettings, format_phrase};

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

    pub fn with_alert_channel(mut self, channel_id: Option<String>) -> Self {
        if let Some(channel_id) = channel_id.filter(|value| !value.trim().is_empty()) {
            self.worker = self.worker.with_alert_channel(channel_id);
        }
        self
    }

    pub fn with_fallback_channel(mut self, channel_id: Option<String>) -> Self {
        if let Some(channel_id) = channel_id.filter(|value| !value.trim().is_empty()) {
            self.worker = self.worker.with_fallback_channel(channel_id);
        }
        self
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
        self.worker
            .drain(self.discord.as_ref(), self.now(), 100)
            .await
            .map_err(|error| error.to_string())
    }

    /// Record that the bot loop runs now. The next start measures an outage
    /// from this time.
    pub fn record_online(&self) {
        let db = self.lock();
        if let Err(error) = crate::engine::record_online(&db, self.now()) {
            eprintln!("last online record failed: {error}");
        }
    }

    /// The start sequence before the dispatch loop. Deadlines inside an
    /// outage are held first (D-054), then the backfill reads the gap, and
    /// only then the deadline tick can expire an offer or open a decision.
    pub async fn startup_recovery(&self) {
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
        let _ = tokio::time::timeout(std::time::Duration::from_secs(60), self.backfill()).await;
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

    async fn backfill_users(
        &self,
        only: Option<&HashSet<String>>,
    ) -> Result<BackfillReport, String> {
        let cursors = {
            let db = self.lock();
            DmCursorRepo::list(db.conn()).map_err(|error| error.to_string())?
        };
        let mut report = BackfillReport::default();
        let mut failure_event: Option<String> = None;
        for cursor in cursors {
            if only.is_some_and(|only| !only.contains(&cursor.user_id)) {
                continue;
            }
            if self.left_event(&cursor.user_id)?.is_some() {
                // D-051: a person who left gets no backfill and no answer.
                self.finish_backfill_user(&cursor.user_id);
                continue;
            }
            let user = DiscordUserId::new(cursor.user_id.clone());
            let after = cursor.last_seen_message_id.as_ref().map(MessageId::new);
            let messages = match self.discord.fetch_dm_after(&user, after.as_ref()).await {
                Ok(messages) => messages,
                Err(error) => {
                    eprintln!("DM backfill failed for one participant: {error}");
                    report.failed += 1;
                    if failure_event.is_none() {
                        let db = self.lock();
                        failure_event = EventRepo::active_for_user(db.conn(), &cursor.user_id)
                            .ok()
                            .flatten()
                            .map(|event| event.id);
                    }
                    if permanent_backfill_error(&error) {
                        self.finish_backfill_user(&cursor.user_id);
                    }
                    continue;
                }
            };
            let mut user_failed = false;
            for message in messages {
                let mut complete = true;
                for attachment in &message.attachments {
                    match self
                        .attachment(
                            &cursor.user_id,
                            &cursor.channel_id,
                            &message.message_id.0,
                            None,
                            attachment,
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
                    &cursor.user_id,
                    &cursor.channel_id,
                    Some(&message.message_id.0),
                    now,
                ) {
                    eprintln!("DM backfill cursor update failed: {error}");
                    user_failed = true;
                    break;
                }
            }
            if user_failed {
                report.failed += 1;
            } else {
                self.finish_backfill_user(&cursor.user_id);
            }
            if user_failed && failure_event.is_none() {
                let db = self.lock();
                failure_event = EventRepo::active_for_user(db.conn(), &cursor.user_id)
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
        channel_id: &str,
        message_id: &str,
        author_name: Option<&str>,
        attachment: &DmAttachment,
    ) -> Result<(), String> {
        let settings: EventSettings =
            serde_json::from_str(&event.settings_json).map_err(|error| error.to_string())?;
        if attachment.size > settings.max_file_bytes {
            self.notify(
                user_id,
                "That seed is larger than this event allows. Send a smaller file.",
            )
            .await;
            self.mark_processed(user_id, message_id, &attachment.id)?;
            self.update_cursor(user_id, channel_id, message_id)?;
            return Ok(());
        }
        let bytes = match self
            .fetcher
            .fetch(&attachment.url, settings.max_file_bytes)
            .await
        {
            Ok(bytes) => bytes,
            Err(error) => {
                self.notify(
                    user_id,
                    "The seed download failed. Please send the file again.",
                )
                .await;
                return Err(error.to_string());
            }
        };
        let participant = {
            let db = self.lock();
            swap_db::ParticipantRepo::get(db.conn(), &event.id, user_id)
                .map_err(|error| error.to_string())?
        };
        let display_name = author_name
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                participant
                    .as_ref()
                    .map(|participant| participant.display_name.clone())
                    .unwrap_or_else(|| user_id.to_string())
            });
        let timezone = participant
            .as_ref()
            .map(|participant| participant.timezone.clone())
            .unwrap_or_else(|| "UTC".to_string());
        let max_handoffs = participant
            .as_ref()
            .map(|participant| participant.max_handoffs)
            .unwrap_or(20);
        let db = self.db.clone();
        let store = self.store.clone();
        let preparer = self.preparer.clone();
        let event_id = event.id.clone();
        let user = user_id.to_string();
        let filename = attachment.filename.clone();
        let now = self.now();
        let outcome = tokio::task::spawn_blocking(move || {
            let db = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            join_with_seed(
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
                now,
            )
        })
        .await
        .map_err(|error| error.to_string())?;
        match outcome {
            Ok(outcome) => {
                if !outcome.replaced && !outcome.held {
                    self.enqueue_pack_after_join(&event.id, user_id, now)?;
                }
                self.mark_processed(user_id, message_id, &attachment.id)?;
                self.update_cursor(user_id, channel_id, message_id)?;
                Ok(())
            }
            Err(error) if terminal_join(&error) => {
                self.notify(user_id, &join_message(&error)).await;
                self.mark_processed(user_id, message_id, &attachment.id)?;
                self.update_cursor(user_id, channel_id, message_id)?;
                Ok(())
            }
            Err(error) => {
                self.notify(
                    user_id,
                    "The seed was not stored. Please send the file again or ask the host.",
                )
                .await;
                Err(error.to_string())
            }
        }
    }

    /// Send the starter pack to a participant who joins while Round 1 is open.
    ///
    /// The pack is enqueued in the durable outbox. A failed DM stays in the
    /// outbox for the worker and the private-thread fallback.
    fn enqueue_pack_after_join(
        &self,
        event_id: &str,
        user_id: &str,
        now: i64,
    ) -> Result<(), String> {
        let db = self.lock();
        let Some(pack) =
            PackRepo::get_for_event(db.conn(), event_id).map_err(|error| error.to_string())?
        else {
            return Ok(());
        };
        let Some(round) =
            RoundRepo::get(db.conn(), event_id, 1).map_err(|error| error.to_string())?
        else {
            return Ok(());
        };
        if round.status != RoundStatus::Open {
            return Ok(());
        }
        let deadline = round.deadline_at.unwrap_or(now);
        let delivery = PendingDelivery::Pack {
            user_id: user_id.to_string(),
            filename: pack.filename.clone(),
            sha256: pack.sha256.clone(),
            caption: format!(
                "Starter pack {}. Send your seed before <t:{deadline}:f> (<t:{deadline}:R>).",
                pack.filename
            ),
        };
        enqueue_pending(db.conn(), event_id, &delivery, now).map_err(|error| error.to_string())?;
        drop(db);
        self.wake.notify_one();
        Ok(())
    }

    async fn handle_attachment(
        &self,
        user_id: &DiscordUserId,
        channel_id: &DiscordChannelId,
        message_id: &str,
        author_name: Option<&str>,
        attachment: &DmAttachment,
    ) -> Result<(), String> {
        self.attachment(
            &user_id.0,
            &channel_id.0,
            message_id,
            author_name,
            attachment,
        )
        .await
    }

    async fn attachment(
        &self,
        user_id: &str,
        channel_id: &str,
        message_id: &str,
        author_name: Option<&str>,
        attachment: &DmAttachment,
    ) -> Result<(), String> {
        {
            let db = self.lock();
            if ProcessedAttachmentRepo::is_processed(db.conn(), user_id, message_id, &attachment.id)
                .map_err(|error| error.to_string())?
            {
                return Ok(());
            }
        }

        if self.left_event(user_id)?.is_some() {
            // D-051: one direct answer to the person's own message, nothing
            // else. A DM attachment cannot get an ephemeral answer.
            self.notify(
                user_id,
                "You left this event. Only the host can restore you.",
            )
            .await;
            self.mark_processed(user_id, message_id, &attachment.id)?;
            self.update_cursor(user_id, channel_id, message_id)?;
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
                        self.update_cursor(user_id, channel_id, message_id)?;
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
                            "You are already in an event that has not started. Finish or leave it before you send another seed.",
                        )
                        .await;
                        self.mark_processed(user_id, message_id, &attachment.id)?;
                        self.update_cursor(user_id, channel_id, message_id)?;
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
                                    channel_id,
                                    message_id,
                                    author_name,
                                    attachment,
                                )
                                .await;
                        }
                        Some(swap_core::Membership::Seeded) => {
                            return self
                                .join_seed(
                                    &event,
                                    user_id,
                                    channel_id,
                                    message_id,
                                    author_name,
                                    attachment,
                                )
                                .await;
                        }
                        Some(swap_core::Membership::Active) => {
                            self.notify(
                                user_id,
                                "You already sent a seed. Wait for the host to start the event.",
                            )
                            .await;
                            self.mark_processed(user_id, message_id, &attachment.id)?;
                            self.update_cursor(user_id, channel_id, message_id)?;
                            return Ok(());
                        }
                        Some(swap_core::Membership::Left | swap_core::Membership::Removed) => {
                            self.notify(
                                user_id,
                                "You left this event. Only the host can restore you.",
                            )
                            .await;
                            self.mark_processed(user_id, message_id, &attachment.id)?;
                            self.update_cursor(user_id, channel_id, message_id)?;
                            return Ok(());
                        }
                    }
                }
                self.notify(user_id, "There is no active swap event for you.")
                    .await;
                self.mark_processed(user_id, message_id, &attachment.id)?;
                self.update_cursor(user_id, channel_id, message_id)?;
                return Ok(());
            }
        };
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
            self.notify(
                user_id,
                "You have no active track. Claim an offer before you send a file.",
            )
            .await;
            self.mark_processed(user_id, message_id, &attachment.id)?;
            return Ok(());
        };
        let cutoff = assignment.claimed_at.unwrap_or(assignment.offered_at);
        if !message_is_current(message_id, cutoff) {
            self.notify(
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
            self.notify(
                user_id,
                "That file is larger than this event allows. Send a smaller file.",
            )
            .await;
            self.mark_processed(user_id, message_id, &attachment.id)?;
            return Ok(());
        }

        let bytes = match self
            .fetcher
            .fetch(&attachment.url, settings.max_file_bytes)
            .await
        {
            Ok(bytes) => bytes,
            Err(error) => {
                self.notify(
                    user_id,
                    "The file download failed. Please send the file again.",
                )
                .await;
                return Err(error.to_string());
            }
        };

        let db = self.db.clone();
        let store = self.store.clone();
        let preparer = self.preparer.clone();
        let event_id = event.id.clone();
        let user = user_id.to_string();
        let filename = attachment.filename.clone();
        let source_message = message_id.to_string();
        let source_attachment = attachment.id.clone();
        let now = self.now();
        let outcome = tokio::task::spawn_blocking(move || {
            let db = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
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
                },
                now,
            )
        })
        .await
        .map_err(|error| error.to_string())?;

        match outcome {
            Ok(_) | Err(EngineError::AttachmentAlreadyProcessed) => {
                self.update_cursor(user_id, channel_id, message_id)?;
                Ok(())
            }
            Err(error) if terminal_submit(&error) => {
                self.notify(user_id, &submit_message(&error)).await;
                self.mark_processed(user_id, message_id, &attachment.id)?;
                self.update_cursor(user_id, channel_id, message_id)?;
                Ok(())
            }
            Err(error) => {
                self.notify(
                    user_id,
                    "The file was not stored. Please try again or ask the host.",
                )
                .await;
                Err(error.to_string())
            }
        }
    }

    async fn handle_join(
        &self,
        user_id: &str,
        options: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), String> {
        let event = {
            let db = self.lock();
            EventRepo::signup_event(db.conn()).map_err(|error| error.to_string())?
        };
        let Some(event) = event else {
            self.notify(user_id, "There is no signup event open now.")
                .await;
            return Ok(());
        };
        let active = {
            let db = self.lock();
            EventRepo::active_for_user(db.conn(), user_id).map_err(|error| error.to_string())?
        };
        if active.is_some() {
            self.notify(
                user_id,
                "You are already in an active event. Finish or leave it before you join another.",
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
                "You are already in an event that has not started. Finish or leave it before you join another.",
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
            Some(swap_core::Membership::Seeded | swap_core::Membership::Active) => {
                self.notify(
                    user_id,
                    "You already sent a seed. Wait for the host to start.",
                )
                .await;
                return Ok(());
            }
            Some(swap_core::Membership::Left | swap_core::Membership::Removed) => {
                self.notify(
                    user_id,
                    "You left this event. Only the host can restore you.",
                )
                .await;
                return Ok(());
            }
            Some(swap_core::Membership::SignedUp) | None => {}
        }
        // `tracks` replaced `max_handoffs`; a client with a cached command list can
        // still send the old name for a while.
        let track_count = options
            .get("tracks")
            .or_else(|| options.get("max_handoffs"));
        let has_options = options.contains_key("timezone") || track_count.is_some();
        if participant.is_none() || has_options {
            let timezone = options
                .get("timezone")
                .map(String::as_str)
                .filter(|value| {
                    !value.trim().is_empty()
                        && value.len() <= 64
                        && value.contains('/')
                        && !value.contains(' ')
                })
                .or_else(|| {
                    participant
                        .as_ref()
                        .map(|participant| participant.timezone.as_str())
                })
                .unwrap_or("UTC")
                .to_string();
            let max_handoffs = track_count
                .and_then(|value| value.parse::<u32>().ok())
                .or_else(|| {
                    participant
                        .as_ref()
                        .map(|participant| participant.max_handoffs)
                })
                .unwrap_or(20)
                .clamp(1, 20);
            let db = self.lock();
            signup(
                &db,
                &event.id,
                user_id,
                user_id,
                &timezone,
                max_handoffs,
                self.now(),
            )
            .map_err(|error| error.to_string())?;
        }
        let settings: EventSettings =
            serde_json::from_str(&event.settings_json).unwrap_or_default();
        let content = signup_message(&settings);
        if let Ok(message_id) = self
            .discord
            .send_dm(
                &DiscordUserId::new(user_id),
                swap_discord::OutboundMessage {
                    nonce: None,
                    content,
                    buttons: Vec::new(),
                },
            )
            .await
        {
            let db = self.lock();
            if let Err(error) =
                DmCursorRepo::set_sent(db.conn(), user_id, "dm", &message_id.0, true, self.now())
            {
                eprintln!("join cursor seed failed: {error}");
            }
        }
        Ok(())
    }

    async fn handle_claim(
        &self,
        event_id: &str,
        user_id: &str,
        assignment_id: Option<&str>,
    ) -> Result<(), String> {
        let assignment_id = match assignment_id.filter(|value| !value.is_empty()) {
            Some(value) => value.to_string(),
            None => {
                let assignment = {
                    let db = self.lock();
                    AssignmentRepo::latest_for_participant(db.conn(), event_id, user_id)
                        .map_err(|error| error.to_string())?
                        .ok_or_else(|| "no active assignment".to_string())?
                };
                if assignment.status != swap_core::AssignmentStatus::Offered {
                    self.notify(user_id, "There is no open offer to claim.")
                        .await;
                    return Ok(());
                }
                assignment.id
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
            Ok(_) => Ok(()),
            Err(error) if terminal_claim(&error) => {
                self.notify(user_id, &claim_message(&error)).await;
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
    ) -> Result<(), String> {
        let outcome = {
            let db = self.lock();
            crate::engine::request_extension(&db, event_id, user_id, hours, self.now())
        };
        match outcome {
            Ok(_) => Ok(()),
            Err(error) => {
                self.notify(user_id, &extension_message(&error)).await;
                Ok(())
            }
        }
    }

    async fn handle_title(
        &self,
        event_id: &str,
        user_id: &str,
        track_code: Option<&str>,
        title: &str,
    ) -> Result<(), String> {
        let outcome = {
            let db = self.lock();
            crate::engine::set_track_title_for_user_on_track(
                &db,
                event_id,
                user_id,
                track_code,
                title,
                self.now(),
            )
        };
        match outcome {
            Ok(_) => Ok(()),
            Err(error) => {
                self.notify(user_id, &title_message(&error)).await;
                Ok(())
            }
        }
    }

    async fn handle_skip(&self, event_id: &str, user_id: &str) -> Result<(), String> {
        let db = self.db.clone();
        let event = event_id.to_string();
        let user = user_id.to_string();
        let now = self.now();
        let outcome = tokio::task::spawn_blocking(move || {
            let db = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            skip(&db, &event, &user, now)
        })
        .await
        .map_err(|error| error.to_string())?;
        match outcome {
            Ok(_) => Ok(()),
            Err(error) => {
                eprintln!("skip refused: {error}");
                self.notify(
                    user_id,
                    "There is no open offer to skip. It may have expired or been claimed.",
                )
                .await;
                Ok(())
            }
        }
    }

    async fn active_event(&self, user_id: &str) -> Result<Option<String>, String> {
        let db = self.lock();
        Ok(EventRepo::active_for_user(db.conn(), user_id)
            .map_err(|error| error.to_string())?
            .map(|event| event.id))
    }

    async fn handle_schedule(&self, user_id: &str) -> Result<(), String> {
        let event = {
            let db = self
                .db
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            EventRepo::open_for_user(db.conn(), user_id).map_err(|error| error.to_string())?
        };
        let Some(event) = event else {
            self.notify(user_id, "There is no open swap event for you.")
                .await;
            return Ok(());
        };
        let view = {
            let db = self
                .db
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            participant_schedule(&db, &event.id, user_id, self.clock.now())
                .map_err(|error| error.to_string())?
        };
        let mut content = format!(
            "Your season: {} tracks seen, {} edited, {} days remaining.\n",
            view.seen, view.edited, view.days_remaining
        );
        if let Some(offer) = &view.current_offer {
            content.push_str(&format!(
                "Open offer: {} (round {}).\n",
                offer.track_code, offer.round_no
            ));
        } else {
            content.push_str("No open offer.\n");
        }
        content.push_str("\nYour assignments:\n");
        if view.own.is_empty() {
            content.push_str("No assignment yet. Wait for the next offer.\n");
        } else {
            for turn in &view.own {
                content.push_str(&format!(
                    "R{} · {} · {:?}\n",
                    turn.round_no, turn.track_code, turn.status
                ));
            }
        }
        if view.open
            && let Some(full) = &view.full
        {
            content.push_str("\nOpen schedule:\n");
            for cell in full.iter().take(30) {
                content.push_str(&format!(
                    "R{} · {} · {} · owner {}{}\n",
                    cell.round_no,
                    cell.track_code,
                    cell.participant_name,
                    cell.owner_name,
                    cell.title
                        .as_deref()
                        .map(|title| format!(" · {title}"))
                        .unwrap_or_default()
                ));
            }
            if full.len() > 30 {
                content.push_str("The full matrix is in the host app.\n");
            }
        }
        self.notify(user_id, &content).await;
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
    async fn left_gate(&self, interaction: &InteractionRef, user_id: &str) -> Result<bool, String> {
        if self.left_event(user_id)?.is_none() {
            return Ok(false);
        }
        self.reply(
            interaction,
            "You left this event. Only the host can restore you.",
            Vec::new(),
        )
        .await;
        Ok(true)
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
                "You already left this event. Only the host can restore you."
            } else {
                "You are not in an open swap event."
            };
            self.reply(interaction, content, Vec::new()).await;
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
                "This confirmation expired after 15 minutes. Nothing changed. Use /swap leave to start again.",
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
                "You left the event. A seed that you own stays, and your past credits keep your name. The bot sends you no DMs unless the host asks you to return. Only the host can restore you."
            }
            Err(EngineError::ParticipantLeft) => {
                "You already left this event. Only the host can restore you."
            }
            Err(EngineError::ParticipantNotFound(_)) => "You are not in this swap event.",
            Err(error) => {
                eprintln!("leave failed: {error}");
                "The leave failed. Nothing changed. Try again or ask the host."
            }
        };
        self.reply(interaction, content, Vec::new()).await;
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
                "Welcome back. You get your planned turns again from the next round that opens."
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
        self.reply(interaction, content, Vec::new()).await;
        Ok(())
    }

    async fn reply(&self, interaction: &InteractionRef, content: &str, buttons: Vec<Button>) {
        if let Err(error) = self
            .discord
            .reply_ephemeral(
                interaction,
                InteractionReply {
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
        let delivery = PendingDelivery::Dm {
            user_id: user_id.to_string(),
            content: content.to_string(),
        };
        let queued = {
            let db = self.lock();
            let event = EventRepo::open_for_user(db.conn(), user_id)
                .and_then(|event| match event {
                    Some(event) => Ok(Some(event)),
                    None => EventRepo::signup_event(db.conn()),
                })
                .map_err(|error| error.to_string());
            event.and_then(|event| match event {
                Some(event) => enqueue_pending(db.conn(), &event.id, &delivery, self.now())
                    .map_err(|error| error.to_string()),
                None => Ok(false),
            })
        };
        match queued {
            Ok(true) => self.wake.notify_one(),
            queued => {
                if let Err(error) = queued {
                    eprintln!("notice enqueue failed: {error}");
                }
                if let Err(error) = self
                    .discord
                    .send_dm(
                        &DiscordUserId::new(user_id),
                        swap_discord::OutboundMessage::text(content),
                    )
                    .await
                {
                    eprintln!("notice DM failed: {error}");
                }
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
fn welcome_back(outage: &crate::engine::OutageReport) -> String {
    let length = crate::engine::human_duration(outage.to - outage.from);
    let held = if outage.tracks.is_empty() {
        "No deadline fell inside the outage.".to_string()
    } else {
        format!(
            "No deadline inside the outage expired. Held tracks: {}. Recommended: extend them by {length} with the welcome-back card in the host app.",
            outage.tracks.join(", ")
        )
    };
    format!(
        "Welcome back. The bot was offline for {length}, from <t:{}:f> to <t:{}:f>. {held} Commands and buttons sent in that time did not reach the bot. A person who ran /swap join during the outage must run it again.",
        outage.from, outage.to
    )
}

/// The private answer to a command or button. The real answer is a DM.
const ACK_TEXT: &str = "Got it. The bot answers in your direct messages.";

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
        match event {
            InboundEvent::DmAttachment {
                user_id,
                channel_id,
                message_id,
                author_name,
                attachment,
            } => {
                self.handle_attachment(
                    &user_id,
                    &channel_id,
                    &message_id.0,
                    author_name.as_deref(),
                    &attachment,
                )
                .await
            }
            InboundEvent::Button {
                interaction,
                user_id,
                custom_id,
                ..
            } => match custom_id.action() {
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
                _ if self.left_gate(&interaction, &user_id.0).await? => Ok(()),
                Action::Claim => {
                    self.reply(&interaction, ACK_TEXT, Vec::new()).await;
                    self.handle_claim(custom_id.event_id(), &user_id.0, custom_id.token())
                        .await
                }
                Action::Skip => {
                    self.reply(&interaction, ACK_TEXT, Vec::new()).await;
                    self.handle_skip(custom_id.event_id(), &user_id.0).await
                }
                Action::Extend => {
                    self.reply(&interaction, ACK_TEXT, Vec::new()).await;
                    self.handle_extension(custom_id.event_id(), &user_id.0, 6)
                        .await
                }
                _ => Ok(()),
            },
            InboundEvent::SlashCommand {
                interaction,
                user_id,
                command,
                options,
                ..
            } => {
                if command == swap_discord::SlashCommand::Leave {
                    return self.leave_prompt(&interaction, &user_id.0, None).await;
                }
                if self.left_gate(&interaction, &user_id.0).await? {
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
                        self.handle_claim(&event_id, &user_id.0, None).await
                    }
                    swap_discord::SlashCommand::Skip => {
                        let Some(event_id) = self.active_event(&user_id.0).await? else {
                            self.notify(&user_id.0, "There is no active swap event for you.")
                                .await;
                            return Ok(());
                        };
                        self.handle_skip(&event_id, &user_id.0).await
                    }
                    swap_discord::SlashCommand::Extend => {
                        let Some(event_id) = self.active_event(&user_id.0).await? else {
                            self.notify(&user_id.0, "There is no active swap event for you.")
                                .await;
                            return Ok(());
                        };
                        let hours = options
                            .get("hours")
                            .and_then(|value| value.parse::<i64>().ok())
                            .unwrap_or(6);
                        self.handle_extension(&event_id, &user_id.0, hours).await
                    }
                    swap_discord::SlashCommand::Title => {
                        let Some(event_id) = self.active_event(&user_id.0).await? else {
                            self.notify(&user_id.0, "There is no active swap event for you.")
                                .await;
                            return Ok(());
                        };
                        let Some(title) = options.get("title") else {
                            self.notify(&user_id.0, "Send /swap title with the final track name.")
                                .await;
                            return Ok(());
                        };
                        let track_code = options.get("track").map(String::as_str);
                        self.handle_title(&event_id, &user_id.0, track_code, title)
                            .await
                    }
                    swap_discord::SlashCommand::Join => {
                        self.handle_join(&user_id.0, &options).await
                    }
                    swap_discord::SlashCommand::Status => self.handle_schedule(&user_id.0).await,
                    swap_discord::SlashCommand::Submit => {
                        self.notify(
                        &user_id.0,
                        "To submit, send your edited file to this direct message. The latest file before the deadline counts.",
                    )
                    .await;
                        Ok(())
                    }
                    swap_discord::SlashCommand::FillIn => {
                        self.notify(
                        &user_id.0,
                        "The host picks fill-ins. If the host needs you, the bot sends you an offer here.",
                    )
                    .await;
                        Ok(())
                    }
                    swap_discord::SlashCommand::Schedule => self.handle_schedule(&user_id.0).await,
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
                                self.notify(
                                &user_id.0,
                                "You are paused. The queue stops new offers. Use /swap resume when you are ready.",
                            )
                            .await;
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
                                    "You are ready. The next offer can come with the next release.",
                                )
                                .await;
                                Ok(())
                            }
                            Err(error) => Err(error.to_string()),
                        }
                    }
                    swap_discord::SlashCommand::Help => {
                        let settings = {
                            let db = self.lock();
                            EventRepo::open_for_user(db.conn(), &user_id.0)
                                .map_err(|error| error.to_string())?
                                .and_then(|event| {
                                    serde_json::from_str::<EventSettings>(&event.settings_json).ok()
                                })
                        };
                        self.notify(&user_id.0, &help_message(settings.as_ref()))
                            .await;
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
        self.queue_sender(&user_id)?
            .send(event)
            .map_err(|_| "the inbound queue is closed".to_string())
    }

    /// Discord does not replay the gap. Gate live events for every known
    /// participant and let the dispatcher run the backfill now.
    async fn reconnected(&self) {
        self.mark_backfill_pending();
        self.gateway_down.store(false, Ordering::SeqCst);
        self.wake.notify_one();
    }

    /// Hold live events and the deadline tick from the moment the gateway
    /// closes, not only from the reconnect.
    async fn disconnected(&self) {
        self.gateway_down.store(true, Ordering::SeqCst);
        self.mark_backfill_pending();
    }
}

const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;
/// The host clock and the Discord clock can differ. Allow a short window so a
/// real submission right after a claim is not treated as old.
const CLOCK_SKEW_SECS: i64 = 600;

/// Discord message ids carry a millisecond timestamp. A backfill can return an
/// attachment from before the current claim. Accept it only when the id is
/// numeric and not more than the skew window older than the claim.
fn message_is_current(message_id: &str, cutoff_secs: i64) -> bool {
    message_sent_at(message_id).is_none_or(|sent_at| sent_at + CLOCK_SKEW_SECS >= cutoff_secs)
}

/// The send time of a Discord message in UTC seconds, from its snowflake id.
/// A test id that is not numeric has no send time.
pub(crate) fn message_sent_at(message_id: &str) -> Option<i64> {
    let id = message_id.parse::<u64>().ok()?;
    Some(((id >> 22) as i64 + DISCORD_EPOCH_MS) / 1000)
}

fn terminal_join(error: &EngineError) -> bool {
    matches!(
        error,
        EngineError::AlreadySeeded
            | EngineError::ParticipantLeft
            | EngineError::WrongEventState { .. }
            | EngineError::File(_)
            | EngineError::WrongTrackFormat { .. }
            | EngineError::Prepare(_)
            | EngineError::Settings(_)
    )
}

/// The one track format sentence (D-087).
fn wrong_format_message(required: &str) -> String {
    format!(
        "This swap uses .{required} files. Send your track as {}.",
        format_phrase(required)
    )
}

fn signup_message(settings: &EventSettings) -> String {
    let max_mib = settings.max_file_bytes / (1024 * 1024);
    let seed = match settings.track_extensions().as_slice() {
        [format] => format!("Send one seed as {}", format_phrase(format)),
        formats => format!(
            "Send one seed file ({})",
            formats
                .iter()
                .map(|extension| format!(".{extension}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    format!(
        "You are signed up. {seed} no larger than {max_mib} MiB to this direct message. A seed is a track you made. The host starts the event after the roster locks."
    )
}

fn help_message(settings: Option<&EventSettings>) -> String {
    let help = "Everything happens in this direct message. When a track is offered, press Claim or Skip. Send your edited file here before the deadline. Need more time? Use /swap extend. Need a break? Use /swap pause, then /swap resume. To quit, use /swap leave. The last editor names the track with /swap title.";
    match settings.and_then(|settings| settings.track_format.as_deref()) {
        Some(format) => format!("This swap uses .{format} files. {help}"),
        None => help.to_string(),
    }
}

fn join_message(error: &EngineError) -> String {
    match error {
        EngineError::AlreadySeeded => "You already sent a seed.".to_string(),
        EngineError::ParticipantLeft => {
            "You left this event. Only the host can restore you.".to_string()
        }
        EngineError::WrongEventState { .. } => {
            "Seed intake is closed. Ask the host about the fill-in path.".to_string()
        }
        EngineError::WrongTrackFormat { required, .. } => wrong_format_message(required),
        EngineError::File(_) | EngineError::Prepare(_) => {
            "That seed file is not allowed. Check the format and size.".to_string()
        }
        _ => "The seed was rejected. Ask the host for help.".to_string(),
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
    )
}

fn title_message(error: &EngineError) -> String {
    match error {
        EngineError::EmptyTitle | EngineError::TitleTooLong => {
            "Use a title between 1 and 80 characters.".to_string()
        }
        EngineError::NotTitleHolder => {
            "Only the final holder, the previous submitter, or the host can name the track."
                .to_string()
        }
        EngineError::TitleAlreadySet => {
            "The track already has a title. Ask the host to change it.".to_string()
        }
        EngineError::WrongEventState { .. } => "Titles are closed for this event now.".to_string(),
        _ => "The title was not saved. Try again or ask the host.".to_string(),
    }
}

fn extension_message(error: &EngineError) -> String {
    match error {
        EngineError::NoActiveAssignment => {
            "You have no claimed track to extend. Claim an offer first.".to_string()
        }
        EngineError::InvalidExtensionHours => "Ask for 1, 6, or 12 hours.".to_string(),
        EngineError::ExtensionLimit => {
            "This assignment has used its extensions. Submit, skip, or ask the host.".to_string()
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

fn submit_message(error: &EngineError) -> String {
    match error {
        EngineError::NoActiveAssignment => {
            "You have no active track. Claim an offer first.".to_string()
        }
        EngineError::FormatChange { current, submitted } => {
            format!("Keep the same file format. This track uses .{current}, not .{submitted}.")
        }
        EngineError::WrongTrackFormat { required, .. } => wrong_format_message(required),
        EngineError::OfferExpired => "The offer expired. Wait for the next offer.".to_string(),
        EngineError::DeadlinePassed => {
            "You sent this file after the edit deadline. The file was not stored. Ask the host for more time."
                .to_string()
        }
        EngineError::WrongAssignmentState(state) => {
            format!("That track is in state {state:?} and cannot accept a file now.")
        }
        _ => "The file was rejected. Check the file and try again.".to_string(),
    }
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

    #[test]
    fn a_message_from_before_the_claim_is_not_current() {
        let claimed_at = 1_700_000_000;
        assert!(!message_is_current(
            &snowflake(claimed_at - CLOCK_SKEW_SECS - 1),
            claimed_at
        ));
        assert!(message_is_current(
            &snowflake(claimed_at - CLOCK_SKEW_SECS),
            claimed_at
        ));
        assert!(message_is_current(&snowflake(claimed_at), claimed_at));
        assert!(message_is_current(&snowflake(claimed_at + 100), claimed_at));
    }

    fn one_format(format: &str) -> EventSettings {
        EventSettings {
            track_format: Some(format.to_string()),
            ..EventSettings::default()
        }
    }

    // TODO(scenario, after approval): A seed in another format is refused with the track format
    #[test]
    fn a_wrong_format_names_the_track_format() {
        let error = EngineError::WrongTrackFormat {
            required: "it".to_string(),
            submitted: "xm".to_string(),
        };
        let expected = "This swap uses .it files. Send your track as an .it file.";
        assert!(terminal_join(&error));
        assert!(terminal_submit(&error));
        assert_eq!(join_message(&error), expected);
        assert_eq!(submit_message(&error), expected);
    }

    // TODO(scenario, after approval): Participant copy names the track format
    #[test]
    fn the_signup_and_help_messages_name_the_track_format() {
        let signup = signup_message(&one_format("it"));
        assert!(signup.contains("Send one seed as an .it file"), "{signup}");
        assert!(!signup.contains(".xm"), "{signup}");
        assert!(help_message(Some(&one_format("mod"))).starts_with("This swap uses .mod files."));
        let several = EventSettings {
            allowed_extensions: vec!["it".to_string(), "xm".to_string()],
            ..EventSettings::default()
        };
        assert!(signup_message(&several).contains("(.it, .xm)"));
        assert!(help_message(Some(&several)).starts_with("Everything happens"));
        assert!(help_message(None).starts_with("Everything happens"));
    }

    #[test]
    fn a_non_snowflake_test_id_is_current() {
        assert!(message_is_current("m-backfill", 2_000));
    }
}
