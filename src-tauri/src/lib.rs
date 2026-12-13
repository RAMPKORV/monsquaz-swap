pub mod audio;
mod backup_host;
// The setup service starts this host after it reads the keychain token.
#[cfg(feature = "live")]
mod gateway_host;
mod handover_export;
mod host;
#[cfg(feature = "live")]
mod live_runtime;
pub mod logging;
mod preview;
pub mod render;
mod setup_host;

#[cfg(feature = "e2e")]
pub use host::e2e_api;

use serde::Serialize;
use swap_core::CORE_VERSION;
use tauri::{Manager, WindowEvent};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Health {
    status: &'static str,
    app_version: &'static str,
    core_version: &'static str,
}

/// D-133: keep the OS sign-in item in step with the host setting. The bot
/// only answers while the app runs, so a restart of the computer must start
/// the app again unless the host turned this off.
fn apply_start_at_login(app: &tauri::AppHandle, enabled: bool) {
    // A development build must not add the build directory to the host's
    // sign-in items. The smoke test sets the same switch, because it runs an
    // installed-style binary on a shared machine.
    if cfg!(debug_assertions) || std::env::var_os("MSW_NO_AUTOSTART").is_some() {
        return;
    }
    // An AppImage runs from a temporary mount. The autostart plugin would
    // point at that mount, which is gone after a restart. Write the login
    // item against the AppImage file itself instead.
    #[cfg(target_os = "linux")]
    if apply_appimage_start_at_login(enabled) {
        return;
    }
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    if let Err(error) = result {
        eprintln!("start at login: {error}");
    }
}

/// D-133: the AppImage path is stable; the mount path is not. Returns true
/// when this process runs from an AppImage, so the plugin is not used.
#[cfg(target_os = "linux")]
fn apply_appimage_start_at_login(enabled: bool) -> bool {
    let Some(appimage) = std::env::var_os("APPIMAGE") else {
        return false;
    };
    let home = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|home| home.join(".config"))
        });
    let Some(home) = home else {
        eprintln!("start at login: no config folder for the AppImage");
        return true;
    };
    let path = home.join("autostart").join("monsquaz-swap.desktop");
    let result = if enabled {
        path.parent()
            .map(std::fs::create_dir_all)
            .unwrap_or(Ok(()))
            .and_then(|()| host::write_atomic(&path, appimage_desktop_entry(&appimage).as_bytes()))
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    };
    if let Err(error) = result {
        eprintln!("start at login: {error}");
    }
    true
}

/// The desktop entry for one AppImage. The Exec value is quoted for a path
/// with spaces.
#[cfg(target_os = "linux")]
fn appimage_desktop_entry(appimage: &std::ffi::OsStr) -> String {
    let path = std::path::Path::new(appimage);
    let path = path
        .to_string_lossy()
        .replace('%', "%%")
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!(
        "[Desktop Entry]\nType=Application\nName=Monsquaz Swap\nComment=Anonymous Discord music-swap host\nExec=\"{path}\"\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    )
}

#[tauri::command]
async fn save_host_settings(
    app: tauri::AppHandle,
    settings: host::SettingsDto,
) -> Result<host::SettingsDto, String> {
    let before = host::read_settings(&app).unwrap_or_default();
    let _restart = before.dm_fallback != settings.dm_fallback;
    #[cfg(feature = "live")]
    let restart_token = if _restart {
        let live = app.state::<live_runtime::LiveRuntime>();
        if live.is_running() {
            let token = app
                .state::<setup_host::BotRuntime>()
                .current_token()
                .map_err(|error| format!("the bot token is not available: {error}"))?
                .ok_or_else(|| "the bot token is not available".to_string())?;
            Some(token)
        } else {
            None
        }
    } else {
        None
    };
    let saved = host::save_settings_values(app.clone(), settings)?;
    // D-133: the host setting drives the OS sign-in item. A failed change is
    // a log line, not a refused save: the setting stays readable and the app
    // applies it again on the next start.
    apply_start_at_login(&app, saved.start_at_login);
    #[cfg(feature = "live")]
    if let Some(token) = restart_token {
        let live = app.state::<live_runtime::LiveRuntime>();
        live.stop()
            .await
            .map_err(|error| format!("settings saved, but the gateway did not stop: {error}"))?;
        if let Err(error) = live.start(
            &app,
            token.clone(),
            saved.guild_id.clone(),
            Some(saved.announcement_channel_id.clone()),
            saved.dm_fallback,
        ) {
            let rollback = live.start(
                &app,
                token,
                before.guild_id.clone(),
                Some(before.announcement_channel_id.clone()),
                before.dm_fallback,
            );
            return Err(match rollback {
                Ok(()) => format!(
                    "settings saved, but the gateway did not start with the new fallback: {error}. The old fallback is active."
                ),
                Err(rollback_error) => format!(
                    "settings saved, but the gateway is offline: {error}. The rollback failed: {rollback_error}"
                ),
            });
        }
    }
    Ok(saved)
}

/// A line from the UI's own error hooks (window.onerror, unhandled
/// rejections). Written to the app log so support can see a webview failure
/// that never reaches the Rust side. Never includes a token or a Discord id.
#[tauri::command]
async fn ui_log(level: String, message: String) {
    match level.as_str() {
        "warn" => logging::warn(&message),
        "error" | "panic" => logging::error(&message),
        _ => logging::info(&message),
    }
}

/// True when this run records a diagnostic log.
#[tauri::command]
async fn log_enabled() -> bool {
    logging::enabled()
}

/// Where the log file is, for Settings and for support.
#[tauri::command]
async fn log_path() -> String {
    logging::log_dir().join("app.log").display().to_string()
}

#[tauri::command]
fn health() -> Health {
    Health {
        status: "ok",
        app_version: env!("CARGO_PKG_VERSION"),
        core_version: CORE_VERSION,
    }
}

/// What a close of the main window does.
#[derive(Debug, PartialEq, Eq)]
enum CloseAction {
    /// The window hides; the app and the bot keep running in the tray.
    HideToTray,
    /// No tray: the app closes, so the host is never left without a window.
    Close,
}

fn close_action(tray_ready: bool) -> CloseAction {
    if tray_ready {
        CloseAction::HideToTray
    } else {
        CloseAction::Close
    }
}

/// Open the log for this run. Called first by `main`, before the webview.
pub fn start_logging() {
    if !logging::enabled() {
        return;
    }
    match logging::init(&logging::log_dir()) {
        Ok(path) => logging::info(&format!("log file {}", path.display())),
        Err(error) => eprintln!("log file unavailable: {error}"),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = preview::register_protocol(tauri::Builder::default());
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            host::show_main_window(app);
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(setup_host::BotRuntime::new())
        .manage(backup_host::BackupRuntime::new());
    #[cfg(feature = "live")]
    let builder = builder.manage(live_runtime::LiveRuntime::new());
    let app = builder
        .setup(|app| {
            app.manage(audio::AudioSupport::resolve(app.handle()));
            setup_host::normalize_stale_session(app.handle());
            if let Err(error) = host::setup_tray(app) {
                eprintln!("tray unavailable: {error}");
            }
            backup_host::spawn_timer(app.handle().clone());
            let settings = host::read_settings(app.handle()).unwrap_or_default();
            apply_start_at_login(app.handle(), settings.start_at_login);
            #[cfg(feature = "live")]
            {
                let token = app
                    .state::<setup_host::BotRuntime>()
                    .current_token()
                    .ok()
                    .flatten();
                if let Some(token) = token
                    && !settings.guild_id.is_empty()
                    && let Err(error) = app.state::<live_runtime::LiveRuntime>().start(
                        app.handle(),
                        token,
                        settings.guild_id.clone(),
                        Some(settings.announcement_channel_id.clone()),
                        settings.dm_fallback,
                    )
                {
                    eprintln!("Discord gateway did not start: {error}");
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && close_action(host::tray_ready()) == CloseAction::HideToTray
            {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            health,
            ui_log,
            log_path,
            log_enabled,
            host::host_mission_control,
            host::host_audit_log,
            host::host_settings,
            save_host_settings,
            host::host_event_setup,
            host::host_people,
            host::host_nudge_person,
            host::host_nudge_needing,
            host::host_check_add_person,
            host::host_add_person,
            host::host_add_seed_for_participant,
            host::host_claim_for_participant,
            host::host_skip_for_participant,
            host::host_extend_for_participant,
            host::host_invite_cohost,
            host::host_revoke_cohost,
            host::host_cohosts,
            host::host_add_availability,
            host::host_remove_availability,
            host::host_set_participant_paused,
            host::host_set_claim_cap,
            host::host_mark_participant_left,
            host::host_restore_participant,
            host::host_restore_removed,
            host::host_answer_restore,
            host::host_cancel_restore,
            host::host_remove_participant,
            host::host_list_blocks,
            host::host_block_person,
            host::host_unblock_person,
            host::host_link_accounts,
            host::host_unlink_accounts,
            host::host_plan,
            host::host_generate_plan,
            host::host_repair_groups,
            host::host_queue_dispatch,
            host::host_plan_edit_candidates,
            host::host_edit_plan_assignment,
            host::host_lock_roster,
            host::host_upload_pack,
            host::host_open_seed_round,
            host::host_extend_seed_deadline,
            host::host_reopen_seed_round,
            host::host_pending_late_seeds,
            host::host_decide_late_seed,
            host::host_move_round_deadline,
            host::host_pause_event,
            host::host_resume_event,
            host::host_decide_seed_review,
            host::host_post_join_message,
            host::host_submit_for_participant,
            host::host_open_round,
            host::host_reveal,
            host::host_reveal_package,
            host::host_album_art,
            host::host_upload_album_art,
            host::host_remove_album_art,
            host::host_export_reveal_zip,
            host::host_handover_sheet,
            host::host_export_handover,
            host::host_export_runbook,
            host::host_export_keepsakes,
            host::host_export_readiness,
            host::host_fill_in_review,
            host::host_assign_fill_in,
            host::host_pass_fill_in,
            host::host_start_fill_in_list,
            host::host_set_track_title,
            host::host_add_track_comment,
            host::host_redact_track_comment,
            host::host_decide_extension,
            host::host_decide_deadline,
            host::host_extend_after_outage,
            host::host_send_outage_note,
            host::host_decide_expiry,
            host::host_start_event,
            host::host_start_queue_event,
            host::host_stop_queue,
            host::host_create_event,
            host::host_delete_event,
            host::host_update_event,
            setup_host::host_bot_validate,
            setup_host::host_bot_guilds,
            setup_host::host_bot_channels,
            setup_host::host_bot_preview,
            setup_host::host_bot_save,
            setup_host::host_bot_members,
            setup_host::host_bot_search_members,
            setup_host::host_bot_member,
            setup_host::host_bot_test_dm,
            setup_host::host_bot_status,
            setup_host::host_bot_repair,
            setup_host::host_bot_clear,
            backup_host::host_backup_status,
            backup_host::host_backup_choose_folder,
            backup_host::host_backup_set_retention,
            backup_host::host_backup_now,
            backup_host::host_backup_purge,
            backup_host::host_backup_delete_incomplete,
            backup_host::host_backup_reveal_folder,
            backup_host::host_writer_takeover,
            backup_host::host_restore_send_to_others,
            backup_host::host_restore_choose_version,
            backup_host::host_restore_choose_folder,
            backup_host::host_restore_source,
            backup_host::host_restore_preview,
            backup_host::host_restore,
            backup_host::host_reload_from_owner,
            backup_host::host_open_recovery_folder
        ])
        .build(tauri::generate_context!())
        .expect("error while building Monsquaz Swap");
    app.run(|app_handle, event| {
        if let tauri::RunEvent::ExitRequested { .. } = event {
            #[cfg(feature = "live")]
            {
                let live = app_handle.state::<live_runtime::LiveRuntime>();
                if live.is_running()
                    && let Err(error) = tauri::async_runtime::block_on(live.stop())
                {
                    eprintln!("Discord gateway did not stop: {error}");
                }
            }
            #[cfg(not(feature = "live"))]
            let _ = app_handle;
        }
    });
}

/// Run the blocking body of a command on the blocking thread pool. A Tauri
/// command that is not `async` runs on the main thread and freezes the
/// window while it reads the database or the disk (MSW-147).
pub(crate) async fn off_main_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(value) => value,
        Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
        Err(error) => panic!("a command task stopped: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // scenario: Closing the window keeps the bot online
    #[test]
    fn closing_the_window_hides_it_to_the_tray_and_quit_exits() {
        // With a tray, a close hides the window: the process and the bot run on.
        assert_eq!(close_action(true), CloseAction::HideToTray);
        // Without a tray the host could not reach the app again, so it closes.
        assert_eq!(close_action(false), CloseAction::Close);
        assert_eq!(host::tray_action("open"), Some(host::TrayAction::Open));
        assert_eq!(host::tray_action("quit"), Some(host::TrayAction::Quit));
        assert_eq!(host::tray_action("other"), None);
        // Quit exits the app; the exit handler stops the bot before the
        // process (and its database connections) ends.
        let source = include_str!("lib.rs");
        let exit = source
            .find("RunEvent::ExitRequested")
            .expect("an exit handler");
        assert!(source[exit..].contains("live.stop()"));
    }

    // scenario: A new install starts at login by default
    #[cfg(target_os = "linux")]
    #[test]
    fn an_appimage_login_item_points_at_the_appimage_file() {
        let entry = appimage_desktop_entry(std::ffi::OsStr::new(
            "/home/me/100% Music/Monsquaz Swap.AppImage",
        ));
        assert!(
            entry.contains("Exec=\"/home/me/100%% Music/Monsquaz Swap.AppImage\""),
            "{entry}"
        );
        assert!(entry.contains("X-GNOME-Autostart-enabled=true"), "{entry}");
    }

    // scenario: A second instance is refused
    #[test]
    fn a_second_instance_only_raises_the_first_window() {
        // The single-instance plugin is the first thing the builder registers,
        // so a second start exits before `setup` can start a bot session.
        let source = include_str!("lib.rs");
        let run = source.find("pub fn run()").expect("the run function");
        let plugin = source[run..]
            .find("tauri_plugin_single_instance::init")
            .expect("the single-instance plugin");
        let setup = source[run..].find(".setup(").expect("the setup hook");
        assert!(plugin < setup);
        // The callback in the first instance raises its window and starts
        // nothing.
        let callback = &source[run + plugin..run + setup];
        let callback = &callback[..callback.find(".plugin(tauri_plugin_notification").unwrap()];
        assert!(
            callback.contains("host::show_main_window(app)"),
            "{callback}"
        );
        assert!(!callback.contains("start"), "{callback}");
    }

    // MSW-147: only `health`, which does no I/O, may run on the main thread.
    // A recorded chore check, not a Gherkin scenario: the owner dropped the
    // "window does not freeze" scenario and kept this guard.
    #[test]
    fn every_command_with_io_is_queue() {
        let sources = [
            ("lib.rs", include_str!("lib.rs")),
            ("host.rs", include_str!("host.rs")),
            ("host/audit.rs", include_str!("host/audit.rs")),
            ("host/decisions.rs", include_str!("host/decisions.rs")),
            ("host/dto.rs", include_str!("host/dto.rs")),
            ("host/mission.rs", include_str!("host/mission.rs")),
            ("host/people.rs", include_str!("host/people.rs")),
            ("host/planner.rs", include_str!("host/planner.rs")),
            ("host/proxy.rs", include_str!("host/proxy.rs")),
            ("host/reveal.rs", include_str!("host/reveal.rs")),
            ("host/setup.rs", include_str!("host/setup.rs")),
            ("backup_host.rs", include_str!("backup_host.rs")),
            ("setup_host.rs", include_str!("setup_host.rs")),
        ];
        let mut blocking = Vec::new();
        for (file, source) in sources {
            let lines: Vec<&str> = source.lines().collect();
            for (index, line) in lines.iter().enumerate() {
                if line.trim() != "#[tauri::command]" {
                    continue;
                }
                let signature = lines[index + 1].trim();
                if !signature.contains("async fn") && !signature.starts_with("fn health(") {
                    blocking.push(format!("{file}: {signature}"));
                }
            }
        }
        assert!(
            blocking.is_empty(),
            "commands on the main thread: {blocking:#?}"
        );
    }

    #[test]
    fn off_main_thread_returns_the_value() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let thread = runtime.block_on(super::off_main_thread(|| std::thread::current().id()));
        assert_ne!(thread, std::thread::current().id());
    }
}
