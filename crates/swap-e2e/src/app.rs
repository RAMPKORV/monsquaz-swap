//! A headless app: the real engine, database, files, clock, and Discord
//! transport. Tests drive the host and the participants through this type.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use swap_core::{AssignmentStatus, EventState};
use swap_db::writer::{self, WriterState};
use swap_db::{AssignmentRepo, Db, EventRepo, ParticipantRepo};
use swap_discord::{
    DiscordGuildId, GatewayConnector, GatewayError, GatewayHealth, GatewayState, HealthSink,
    HttpAttachmentFetcher, HttpDiscordPort, SharedHealth, Supervisor, TwilightConfig,
    connector_with_proxy,
};
use swap_engine::{Clock, EventSettings, InboundService, Mode, OpenMptPreparer};

use crate::clock::FileClock;
use crate::sim::{DiscordSim, InjectMessageRequest};
use crate::workspace::TempWorkspace;

/// The single-writer state that the host can see and act on.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriterStatus {
    /// `free`, `own`, or `foreign`.
    pub state: String,
    /// The short label of the machine that holds the lock.
    pub machine: Option<String>,
    pub epoch: u64,
}

pub const BASE_TIME: i64 = 1_760_000_000;

/// A fixed event secret makes track codes and the plan reproducible.
pub const E2E_SECRET: &str = "000102030405060708090a0b0c0d0e0f";

/// The live gateway task: its stop switch and its join handle.
type GatewayTask = (
    tokio::sync::watch::Sender<bool>,
    tokio::task::JoinHandle<Result<(), GatewayError>>,
);

/// The live stack without the Tauri window.
pub struct HeadlessApp {
    pub sim: DiscordSim,
    pub workspace: TempWorkspace,
    pub clock: FileClock,
    pub db: Arc<Mutex<Db>>,
    pub service: Arc<InboundService>,
    health: Arc<SharedHealth>,
    connector: Arc<dyn GatewayConnector>,
    gateway: Mutex<Option<GatewayTask>>,
    stop: tokio::sync::watch::Sender<bool>,
    dispatch: tokio::task::JoinHandle<()>,
}

impl HeadlessApp {
    pub async fn start() -> Result<Self, String> {
        let config = crate::sim::SimConfig {
            epoch: BASE_TIME,
            ..crate::sim::SimConfig::default()
        };
        let sim = DiscordSim::with_config(config)
            .await
            .map_err(|error| error.to_string())?;
        let workspace = TempWorkspace::new("app").map_err(|error| error.to_string())?;
        let clock = FileClock::new(workspace.clock());
        clock.set(BASE_TIME).map_err(|error| error.to_string())?;
        let db = Db::open(workspace.db()).map_err(|error| error.to_string())?;
        let store = swap_files::BlobStore::new(workspace.files());
        let preparer =
            OpenMptPreparer::discover().unwrap_or_else(|_| OpenMptPreparer::unverified());
        let discord = HttpDiscordPort::with_proxy(sim.token(), sim.http_host())
            .map_err(|error| error.to_string())?;
        let fetcher =
            HttpAttachmentFetcher::with_base(sim.cdn_base()).map_err(|error| error.to_string())?;
        let db = Arc::new(Mutex::new(db));
        let service = Arc::new(
            InboundService::new(
                db.clone(),
                store,
                Arc::new(preparer),
                Arc::new(discord),
                Arc::new(fetcher),
                Arc::new(clock.clone()),
            )
            .with_alert_channel(Some(sim.announcements_channel().to_string()))
            .with_fallback_channel(Some(sim.announcements_channel().to_string())),
        );
        service.mark_backfill_pending();

        let connector = connector_with_proxy(
            TwilightConfig::new(sim.token(), DiscordGuildId::new(sim.guild_id())),
            sim.http_host(),
        )
        .map_err(|error| error.to_string())?;
        let health = Arc::new(SharedHealth::new());
        let gateway_task = Self::spawn_gateway(connector.clone(), service.clone(), health.clone());

        if !sim.wait_ready(Duration::from_secs(10)).await {
            return Err("the gateway did not become ready".to_string());
        }
        if !sim.wait_commands(Duration::from_secs(10)).await {
            return Err("the bot did not register its commands".to_string());
        }

        let (stop, _) = tokio::sync::watch::channel(false);
        let dispatch_stop = stop.subscribe();
        let task_service = service.clone();
        let wake = service.wake_notifier();
        let dispatch = tokio::spawn(async move {
            let mut stop_rx = dispatch_stop;
            loop {
                tokio::select! {
                    changed = stop_rx.changed() => {
                        if changed.is_err() || *stop_rx.borrow() {
                            break;
                        }
                    }
                    _ = wake.notified() => {}
                    _ = tokio::time::sleep(Duration::from_millis(25)) => {}
                }
                let _ = task_service.tick_deadlines();
                let _ = task_service.drain_pending().await;
            }
        });

        Ok(Self {
            sim,
            workspace,
            clock,
            db,
            service,
            health,
            connector,
            gateway: Mutex::new(Some(gateway_task)),
            stop,
            dispatch,
        })
    }

    fn spawn_gateway(
        connector: Arc<dyn GatewayConnector>,
        service: Arc<InboundService>,
        health: Arc<SharedHealth>,
    ) -> GatewayTask {
        let supervisor = Supervisor::new(connector, service).with_health(health);
        let (stop, stop_rx) = tokio::sync::watch::channel(false);
        let handle = tokio::spawn(async move { supervisor.run(stop_rx).await });
        (stop, handle)
    }

    /// Stop the gateway as the host's shutdown does.
    pub async fn stop_gateway(&self) {
        let taken = {
            let mut slot = self
                .gateway
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            slot.take()
        };
        let Some((stop, handle)) = taken else {
            return;
        };
        let _ = stop.send(true);
        let mut handle = handle;
        if tokio::time::timeout(Duration::from_secs(2), &mut handle)
            .await
            .is_err()
        {
            // The WebSocket close handshake can wait for the peer. The task is
            // stopped for the host either way, so publish the state it owes.
            handle.abort();
        }
        let mut health = self.health.snapshot();
        if !matches!(health.state, GatewayState::Stopped | GatewayState::Failed) {
            health.state = GatewayState::Stopped;
            health.last_error = Some("the gateway did not close in time".to_string());
            HealthSink::publish(self.health.as_ref(), health);
        }
    }

    /// Start the gateway again, as Reconnect bot does.
    pub async fn reconnect_gateway(&self) -> Result<(), String> {
        self.stop_gateway().await;
        let gateway = Self::spawn_gateway(
            self.connector.clone(),
            self.service.clone(),
            self.health.clone(),
        );
        {
            let mut slot = self
                .gateway
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *slot = Some(gateway);
        }
        if !self.sim.wait_ready(Duration::from_secs(10)).await {
            return Err("the gateway did not become ready again".to_string());
        }
        Ok(())
    }

    pub fn now(&self) -> i64 {
        self.clock.now()
    }

    pub fn gateway_health(&self) -> Option<GatewayHealth> {
        Some(self.health.snapshot())
    }

    pub fn advance(&self, seconds: i64) -> i64 {
        let now = self
            .clock
            .advance(seconds)
            .expect("the test clock must advance");
        self.sim.set_epoch(now);
        now
    }

    pub fn with_db<T>(&self, read: impl FnOnce(&Db) -> T) -> T {
        let db = self
            .db
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        read(&db)
    }

    pub async fn drain(&self) -> Result<usize, String> {
        let report = self.service.drain_pending().await?;
        Ok(report.sent)
    }

    pub fn setting(&self) -> EventSettings {
        EventSettings {
            mode: Mode::Classic,
            rounds: Some(3),
            pack_type: Some("template_samples".to_string()),
            pack_required: Some(true),
            group_mode: Some("Groups".to_string()),
            group_count: Some(1),
            group_size: Some(6),
            rotation: Some("participants".to_string()),
            scheduler: Some("balanced".to_string()),
            swap_cadence: Some("PerRound".to_string()),
            schedule_visibility: Some("Own".to_string()),
            handoff_policy: Some("Strict".to_string()),
            ..EventSettings::default()
        }
    }

    pub fn async_setting(&self) -> EventSettings {
        EventSettings {
            mode: Mode::Async,
            pack_type: Some("template_samples".to_string()),
            pack_required: Some(true),
            async_expected_songs: Some(4),
            async_claims_per_participant: Some(2),
            async_release_time: Some("00:00".to_string()),
            async_wave_offset_secs: 2 * 60 * 60,
            async_late_seeds: Some(false),
            handoff_policy: Some("Flexible".to_string()),
            ..EventSettings::default()
        }
    }

    pub fn create_event(&self, name: &str) -> Result<String, String> {
        self.create_event_with(name, self.setting())
    }

    pub fn create_event_with(&self, name: &str, settings: EventSettings) -> Result<String, String> {
        settings.validate().map_err(|error| error.to_string())?;
        let id = format!("evt-e2e-{}", self.now());
        swap_engine::create_event_with_secret(
            &self.db(),
            &id,
            name,
            42,
            &settings,
            Some(E2E_SECRET),
            self.now(),
        )
        .map_err(|error| error.to_string())?;
        swap_db::MetaRepo::set(self.db().conn(), "host.current_event", &id)
            .map_err(|error| error.to_string())?;
        Ok(id)
    }

    pub fn upload_pack(&self, event_id: &str, filename: &str, bytes: &[u8]) -> Result<(), String> {
        let store = swap_files::BlobStore::new(self.workspace.files());
        swap_engine::upload_pack(&self.db(), &store, event_id, filename, bytes, self.now())
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub fn open_seed_round(&self, event_id: &str, deadline_at: i64) -> Result<(), String> {
        swap_engine::open_seed_round(
            &self.db(),
            event_id,
            deadline_at,
            Some(self.sim.announcements_channel()),
            self.now(),
        )
        .map(|_| ())
        .map_err(|error| error.to_string())
    }

    pub fn lock_roster(&self, event_id: &str) -> Result<swap_engine::LockOutcome, String> {
        swap_engine::lock_roster(&self.db(), event_id, self.now())
            .map_err(|error| error.to_string())
    }

    pub fn generate_schedule(
        &self,
        event_id: &str,
    ) -> Result<swap_engine::ScheduleOutcome, String> {
        swap_engine::generate_schedule(&self.db(), event_id, self.now())
            .map_err(|error| error.to_string())
    }

    pub fn verify_commitment(&self, event_id: &str) -> Result<bool, String> {
        swap_engine::verify_commitment(&self.db(), event_id)
            .map(|outcome| outcome.verified)
            .map_err(|error| error.to_string())
    }

    pub fn start_event(&self, event_id: &str) -> Result<(), String> {
        swap_engine::start_event_with_channel(
            &self.db(),
            event_id,
            Some(self.sim.announcements_channel()),
            self.now(),
        )
        .map(|_| ())
        .map_err(|error| error.to_string())
    }

    pub fn start_async_event(&self, event_id: &str) -> Result<(), String> {
        swap_engine::start_async_event(&self.db(), event_id, self.now())
            .map_err(|error| error.to_string())
    }

    pub fn dispatch_async_release(&self, event_id: &str) -> Result<usize, String> {
        swap_engine::dispatch_async_release(&self.db(), event_id, self.now())
            .map(|outcome| outcome.offers)
            .map_err(|error| error.to_string())
    }

    pub fn dispatch_async_wave(&self, event_id: &str) -> Result<usize, String> {
        swap_engine::dispatch_async_wave(&self.db(), event_id, self.now())
            .map(|outcome| outcome.offers)
            .map_err(|error| error.to_string())
    }

    pub fn async_coverage(&self, event_id: &str) -> Result<swap_engine::AsyncCoverage, String> {
        swap_engine::async_coverage(&self.db(), event_id).map_err(|error| error.to_string())
    }

    pub fn tick(&self) -> Result<(), String> {
        self.service
            .tick_deadlines()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub fn open_round(&self, event_id: &str, round: u32) -> Result<(), String> {
        swap_engine::open_round(&self.db(), event_id, round, self.now())
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub fn move_round_deadline(
        &self,
        event_id: &str,
        round_no: u32,
        deadline_at: i64,
        reason: &str,
    ) -> Result<(), String> {
        swap_engine::move_round_deadline(
            &self.db(),
            event_id,
            round_no,
            deadline_at,
            reason,
            self.now(),
        )
        .map(|_| ())
        .map_err(|error| error.to_string())
    }

    pub fn assign_fill_in(
        &self,
        event_id: &str,
        track_code: &str,
        round_no: u32,
        user_id: &str,
    ) -> Result<(), String> {
        swap_engine::assign_fill_in(
            &self.db(),
            event_id,
            track_code,
            round_no,
            user_id,
            None,
            self.now(),
        )
        .map(|_| ())
        .map_err(|error| error.to_string())
    }

    pub fn reveal(&self, event_id: &str) -> Result<swap_engine::RevealOutcome, String> {
        swap_engine::reveal_with_channel(
            &self.db(),
            event_id,
            Some(self.sim.reveal_channel()),
            self.now(),
        )
        .map_err(|error| error.to_string())
    }

    pub fn reveal_zip(&self, event_id: &str) -> Result<Vec<u8>, String> {
        let store = swap_files::BlobStore::new(self.workspace.files());
        swap_engine::reveal_zip(&self.db(), &store, event_id).map_err(|error| error.to_string())
    }

    pub fn join(&self, user_id: &str) -> Result<(), String> {
        self.sim
            .command(user_id, "join", BTreeMap::new())
            .map(|_| ())
    }

    pub fn claim(&self, user_id: &str) -> Result<(), String> {
        self.sim
            .command(user_id, "claim", BTreeMap::new())
            .map(|_| ())
    }

    pub fn skip(&self, user_id: &str) -> Result<(), String> {
        self.sim
            .command(user_id, "skip", BTreeMap::new())
            .map(|_| ())
    }

    /// MSW-201: the host adds a file for a participant who cannot send it.
    pub fn host_add_file(
        &self,
        event_id: &str,
        participant_id: &str,
        filename: &str,
        bytes: &[u8],
    ) -> Result<swap_engine::SubmitOutcome, String> {
        let store = swap_files::BlobStore::new(self.workspace.files());
        let preparer = OpenMptPreparer::discover().map_err(|error| error.to_string())?;
        swap_engine::submit_for_participant(
            &self.db(),
            &store,
            &preparer,
            &swap_engine::SubmitRequest {
                event_id,
                user_id: participant_id,
                filename,
                bytes,
            },
            self.now(),
        )
        .map_err(|error| error.to_string())
    }

    pub fn send_file(
        &self,
        user_id: &str,
        filename: &str,
        bytes: &[u8],
        content: &str,
    ) -> Result<(), String> {
        self.sim
            .send_message(InjectMessageRequest {
                user_id: user_id.to_string(),
                content: content.to_string(),
                filename: Some(filename.to_string()),
                bytes_base64: Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
                content_type: Some("application/octet-stream".to_string()),
            })
            .map(|_| ())
    }

    pub async fn wait_for_dm(
        &self,
        user_id: &str,
        needle: &str,
        timeout: Duration,
    ) -> Result<String, String> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(message) = self
                .sim
                .bot_messages_for(user_id)
                .into_iter()
                .find(|message| message.contains(needle))
            {
                return Ok(message);
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "timed out waiting for a DM to {user_id} with {needle:?}; got {:?}",
                    self.sim.bot_messages_for(user_id)
                ));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    pub async fn wait_until(
        &self,
        label: &str,
        timeout: Duration,
        mut check: impl FnMut() -> bool,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            if check() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timed out waiting for {label}"));
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    pub async fn wait_for_assignment(
        &self,
        event_id: &str,
        user_id: &str,
        status: AssignmentStatus,
        timeout: Duration,
    ) -> Result<String, String> {
        let mut track = None;
        self.wait_until("an assignment status", timeout, || {
            let assignment = self.with_db(|db| {
                AssignmentRepo::latest_for_participant(db.conn(), event_id, user_id)
                    .ok()
                    .flatten()
            });
            match assignment {
                Some(assignment) if assignment.status == status => {
                    track = Some(assignment.track_code.clone());
                    true
                }
                _ => false,
            }
        })
        .await?;
        Ok(track.unwrap_or_default())
    }

    pub async fn wait_for_event_state(
        &self,
        event_id: &str,
        state: EventState,
        timeout: Duration,
    ) -> Result<(), String> {
        self.wait_until("the event state", timeout, || {
            self.with_db(|db| {
                EventRepo::get(db.conn(), event_id)
                    .ok()
                    .flatten()
                    .is_some_and(|event| event.state == state)
            })
        })
        .await
    }

    pub async fn wait_for_participant(
        &self,
        event_id: &str,
        user_id: &str,
        timeout: Duration,
    ) -> Result<(), String> {
        self.wait_until("a participant", timeout, || {
            self.with_db(|db| {
                ParticipantRepo::get(db.conn(), event_id, user_id)
                    .ok()
                    .flatten()
                    .is_some()
            })
        })
        .await
    }

    /// The host's backup folder for this run.
    fn backup_root(&self) -> std::path::PathBuf {
        swap_db::backup::backup_root(&self.workspace.path("usb"))
    }

    /// Write a manual backup, as the host's Back up now does.
    pub fn backup(&self) -> Result<String, String> {
        let db = self.db();
        swap_db::backup::create_backup(
            &db,
            &swap_db::backup::BackupTarget {
                root: &self.backup_root(),
                blob_root: &self.workspace.files(),
                app_version: "e2e",
            },
            swap_db::backup::BackupKind::Manual,
            self.now(),
            swap_db::backup::Retention::default(),
        )
        .map(|outcome| outcome.id)
        .map_err(|error| error.to_string())
    }

    /// Restore a backup and start the bot loop again, as the host's restore
    /// and Reconnect bot do.
    pub async fn restore(&self, id: &str) -> Result<(), String> {
        {
            let mut db = self.db();
            let path = self.workspace.db();
            let data = path.parent().ok_or("the database has no folder")?;
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("the database has no file name")?;
            swap_db::backup::restore_backup(
                &self.backup_root(),
                id,
                swap_db::backup::RESTORE_CONFIRMATION,
                data,
                name,
                &self.workspace.files(),
                self.now(),
            )
            .map_err(|error| error.to_string())?;
            *db = Db::open(&path).map_err(|error| error.to_string())?;
        }
        self.service.mark_backfill_pending();
        self.service.startup_recovery().await;
        Ok(())
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Db> {
        self.db
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// This computer's writer id, as the production host persists it.
    pub fn machine_id(&self) -> String {
        writer::load_or_create_machine_id(&self.workspace.root().join("machine-id"))
            .unwrap_or_else(|_| "host-computer".to_string())
    }

    /// The writer state from every lock copy: the database, the backup folder,
    /// and the Discord lease.
    pub fn writer_status(&self) -> Result<WriterStatus, String> {
        let db = self.db();
        let root = self.backup_root();
        let me = self.machine_id();
        let state = writer::check(db.conn(), Some(&root), &me, self.now())
            .map_err(|error| error.to_string())?;
        let epoch = writer::top_epoch(
            &writer::read_locks(db.conn(), Some(&root)).map_err(|error| error.to_string())?,
        );
        Ok(match state {
            WriterState::Free => WriterStatus {
                state: "free".to_string(),
                machine: None,
                epoch,
            },
            WriterState::Own => WriterStatus {
                state: "own".to_string(),
                machine: Some(me.chars().take(8).collect()),
                epoch,
            },
            WriterState::Foreign(lock) => WriterStatus {
                state: "foreign".to_string(),
                machine: Some(lock.machine_label()),
                epoch,
            },
        })
    }

    /// Make a second computer the writer, as that computer's claim does.
    pub fn hold_writer_lock(&self, machine: &str) -> Result<WriterStatus, String> {
        let db = self.db();
        writer::claim(db.conn(), Some(&self.backup_root()), machine, self.now())
            .map_err(|error| error.to_string())?;
        drop(db);
        self.writer_status()
    }

    /// Take the writer role back after the host confirms the takeover.
    pub fn take_over_writer(&self) -> Result<WriterStatus, String> {
        let db = self.db();
        writer::take_over(
            db.conn(),
            Some(&self.backup_root()),
            &self.machine_id(),
            self.now(),
            writer::TAKEOVER_CONFIRMATION,
        )
        .map_err(|error| error.to_string())?;
        drop(db);
        self.writer_status()
    }

    pub async fn shutdown(self) {
        let _ = self.stop.send(true);
        self.stop_gateway().await;
        self.service.stop_queues().await;
        let _ = tokio::time::timeout(Duration::from_secs(2), self.dispatch).await;
    }
}
