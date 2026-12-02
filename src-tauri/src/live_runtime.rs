//! Live Discord runtime: one gateway, one inbound service, one delivery worker.
//!
//! The runtime opens the same SQLite database path as the host commands. The
//! outbox and event state survive an app restart.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use swap_discord::{GatewayHealth, HttpAttachmentFetcher, HttpDiscordPort};
use swap_engine::{InboundService, SystemClock};
use swap_files::BlobStore;
use tauri::{AppHandle, Manager};
use tokio::sync::watch;

use crate::gateway_host::GatewayHost;

struct Running {
    gateway: GatewayHost,
    service: Arc<InboundService>,
    wake: Arc<tokio::sync::Notify>,
    stop: watch::Sender<bool>,
    dispatcher: tauri::async_runtime::JoinHandle<()>,
}

#[derive(Default)]
pub struct LiveRuntime {
    inner: Mutex<Option<Running>>,
}

impl LiveRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_running(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }

    /// Edit the track cards of the people a host move touched. The engine
    /// already wrote the new due; the card reads it from the same database.
    pub fn refresh_cards(&self, event_id: &str, user_ids: &[String]) {
        if user_ids.is_empty() {
            return;
        }
        let service = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .map(|running| running.service.clone());
        let Some(service) = service else {
            return;
        };
        let event_id = event_id.to_string();
        let user_ids = user_ids.to_vec();
        tauri::async_runtime::spawn(async move {
            for user_id in user_ids {
                service.refresh_track_card(&event_id, &user_id).await;
            }
        });
    }

    pub fn wake(&self) {
        if let Some(running) = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
        {
            running.wake.notify_one();
        }
    }

    pub fn health(&self) -> Option<GatewayHealth> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .map(|running| running.gateway.health())
    }

    pub fn start(
        &self,
        app: &AppHandle,
        token: String,
        guild_id: String,
        alert_channel_id: Option<String>,
        dm_fallback: bool,
    ) -> Result<(), String> {
        let mut slot = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot.is_some() {
            return Err("the Discord gateway is already running".to_string());
        }
        let directory = app
            .path()
            .app_data_dir()
            .map_err(|error| error.to_string())?;
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        // Single-writer guard (backup_host::open_as_writer): the OS lock, the
        // bot lock, and the Discord lease, all before the gateway connects.
        let db = Arc::new(Mutex::new(crate::backup_host::open_as_writer(
            app,
            &directory,
            &token,
            alert_channel_id.as_deref(),
        )?));
        let store = BlobStore::new(directory.join("files"));
        // A missing openmpt123 must not stop the bot (D-091). The preparer
        // still scrubs modules and records the A/B check as unverified.
        let preparer = Arc::new(app.state::<crate::audio::AudioSupport>().preparer());
        let discord = Arc::new(HttpDiscordPort::new(&token).map_err(|error| error.to_string())?);
        let fetcher = Arc::new(HttpAttachmentFetcher::new().map_err(|error| error.to_string())?);
        let fallback_channel = if dm_fallback {
            alert_channel_id.clone()
        } else {
            None
        };
        let service = Arc::new(
            InboundService::new(db, store, preparer, discord, fetcher, Arc::new(SystemClock))
                // Host alerts go to the private host channel when one is mapped.
                .with_alert_channel(crate::backup_host::host_alert_channel(
                    app,
                    alert_channel_id,
                ))
                .with_host_user(
                    crate::host::read_settings(app)
                        .ok()
                        .map(|settings| settings.bot_owner_id),
                )
                .with_fallback_channel(fallback_channel),
        );
        service.mark_backfill_pending();
        let gateway = GatewayHost::start(token, guild_id, service.clone())?;
        let (stop, stop_rx) = watch::channel(false);
        let task_service = service.clone();
        let wake = service.wake_notifier();
        let dispatcher_wake = wake.clone();
        let dispatcher = tauri::async_runtime::spawn(async move {
            // Outage shift, then backfill, then the deadline tick.
            task_service.startup_recovery().await;
            let drain_service = task_service;
            run_dispatch_loop(
                Duration::from_secs(30),
                dispatcher_wake,
                stop_rx,
                move || {
                    let service = drain_service.clone();
                    async move {
                        service.record_online();
                        if let Err(error) = service.tick_deadlines() {
                            eprintln!("deadline tick failed: {error}");
                        }
                        let _ =
                            tokio::time::timeout(Duration::from_secs(60), service.retry_backfill())
                                .await;
                        let _ = service.drain_pending().await;
                    }
                },
            )
            .await;
        });
        *slot = Some(Running {
            gateway,
            service,
            wake,
            stop,
            dispatcher,
        });
        Ok(())
    }

    pub async fn stop(&self) -> Result<(), String> {
        let running = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(running) = running {
            let _ = running.stop.send(true);
            running.dispatcher.abort();
            running.service.record_online();
            let gateway = running.gateway.shutdown().await;
            let _ =
                tokio::time::timeout(Duration::from_secs(60), running.service.stop_queues()).await;
            gateway?;
        }
        Ok(())
    }
}

async fn run_dispatch_loop<F, Fut>(
    interval: Duration,
    wake: Arc<tokio::sync::Notify>,
    mut stop: watch::Receiver<bool>,
    mut drain: F,
) where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    loop {
        tokio::select! {
            result = stop.changed() => {
                if result.is_err() || *stop.borrow() {
                    break;
                }
            }
            _ = wake.notified() => {
                drain().await;
            }
            _ = tokio::time::sleep(interval) => {
                drain().await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::sync::{Notify, watch};

    use super::run_dispatch_loop;

    #[tokio::test]
    async fn the_dispatch_loop_drains_on_wake_and_stops() {
        let wake = Arc::new(Notify::new());
        let (stop, stop_rx) = watch::channel(false);
        let ticks = Arc::new(AtomicUsize::new(0));
        let counter = ticks.clone();
        let handle = tokio::spawn(run_dispatch_loop(
            Duration::from_secs(30),
            wake.clone(),
            stop_rx,
            move || {
                let counter = counter.clone();
                async move {
                    counter.fetch_add(1, Ordering::SeqCst);
                }
            },
        ));
        wake.notify_one();
        tokio::time::timeout(Duration::from_secs(2), async {
            while ticks.load(Ordering::SeqCst) == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        stop.send(true).unwrap();
        handle.await.unwrap();
        assert_eq!(ticks.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn the_dispatch_loop_drains_on_the_interval() {
        let wake = Arc::new(Notify::new());
        let (stop, stop_rx) = watch::channel(false);
        let ticks = Arc::new(AtomicUsize::new(0));
        let counter = ticks.clone();
        let handle = tokio::spawn(run_dispatch_loop(
            Duration::from_millis(10),
            wake,
            stop_rx,
            move || {
                let counter = counter.clone();
                async move {
                    counter.fetch_add(1, Ordering::SeqCst);
                }
            },
        ));
        tokio::time::timeout(Duration::from_secs(2), async {
            while ticks.load(Ordering::SeqCst) == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        stop.send(true).unwrap();
        handle.await.unwrap();
        assert!(ticks.load(Ordering::SeqCst) >= 1);
    }
}
