//! The host commands for the Tauri UI. Each submodule owns one view or one action group. This root
//! keeps the data folder, the database and settings helpers, and the tray.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use swap_core::RoundStatus;
use swap_db::{AssignmentRepo, Db, EventRecord, EventRepo, MetaRepo, RoundRepo};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager};

mod audit;
mod decisions;
mod dto;
mod mission;
mod people;
mod planner;
mod proxy;
mod reveal;
mod setup;

pub use self::audit::*;
pub use self::decisions::*;
pub use self::dto::*;
pub use self::mission::*;
pub use self::people::*;
pub use self::planner::*;
pub use self::proxy::*;
pub use self::reveal::*;
pub use self::setup::*;

#[cfg(feature = "e2e")]
pub mod e2e_api;

/// A valid IANA zone name, or "UTC". A new install starts with the zone of
/// the computer, so the host sees local times without a setting.
fn zone_or_utc(zone: Option<String>) -> String {
    zone.filter(|zone| zone != "Etc/UTC" && zone.parse::<chrono_tz::Tz>().is_ok())
        .unwrap_or_else(|| "UTC".to_string())
}

static TRAY_READY: AtomicBool = AtomicBool::new(false);

pub fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Monsquaz Swap", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| tauri::Error::AssetNotFound("default window icon".to_string()))?;
    TrayIconBuilder::new()
        .icon(icon)
        .tooltip("Monsquaz Swap")
        .menu(&menu)
        .on_menu_event(|app, event| match tray_action(event.id.as_ref()) {
            Some(TrayAction::Open) => show_main_window(app),
            // The exit handler in `run` stops the bot before the app ends.
            Some(TrayAction::Quit) => app.exit(0),
            None => {}
        })
        .build(app)?;
    TRAY_READY.store(true, Ordering::Relaxed);
    Ok(())
}

/// A tray menu item.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TrayAction {
    Open,
    Quit,
}

pub(crate) fn tray_action(id: &str) -> Option<TrayAction> {
    match id {
        "open" => Some(TrayAction::Open),
        "quit" => Some(TrayAction::Quit),
        _ => None,
    }
}

/// Show and focus the main window: the tray's Open and a second start.
pub(crate) fn show_main_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn tray_ready() -> bool {
    TRAY_READY.load(Ordering::Relaxed)
}

/// The disk of the data folder is full.
pub(crate) const CODE_DISK_FULL: &str = "MSW-DATA-001";

/// The data folder is read-only or the user cannot write to it.
pub(crate) const CODE_FOLDER_LOCKED: &str = "MSW-DATA-002";

/// The host message for a data folder that cannot take writes, or `None` for
/// another cause. The message names the folder: it shows only on the host's
/// screen, never in a problem report.
fn storage_problem(
    kind: Option<std::io::ErrorKind>,
    sqlite_full: bool,
    folder: &Path,
) -> Option<String> {
    use std::io::ErrorKind;
    let folder = folder.display();
    match (kind, sqlite_full) {
        (Some(ErrorKind::StorageFull | ErrorKind::QuotaExceeded), _) | (_, true) => Some(format!(
            "{CODE_DISK_FULL}: The disk is full. The app cannot save its data in {folder}. Free some disk space, then select Retry."
        )),
        (Some(ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem), _) => Some(format!(
            "{CODE_FOLDER_LOCKED}: The app cannot write to its data folder {folder}. Check the folder permissions, then select Retry."
        )),
        _ => None,
    }
}

/// Try one write in `folder` and return the error kind when it fails.
fn write_check(folder: &Path) -> Option<std::io::ErrorKind> {
    let probe = folder.join(".monsquaz-write-check");
    let result = fs::create_dir_all(folder).and_then(|()| fs::write(&probe, b"ok"));
    let _ = fs::remove_file(&probe);
    result.err().map(|error| error.kind())
}

/// The app data folder, created on the first launch.
fn data_directory(app: &AppHandle) -> Result<PathBuf, String> {
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&directory).map_err(|error| {
        storage_problem(Some(error.kind()), false, &directory).unwrap_or_else(|| error.to_string())
    })?;
    Ok(directory)
}

fn database_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(data_directory(app)?.join("monsquaz.db"))
}

/// Open the event data at `path`. A full disk or a folder without write
/// access gets its own error code and next step.
fn open_data_db(path: &Path) -> Result<Db, String> {
    Db::open(path).map_err(|error| {
        let sqlite_full = error.is_disk_full();
        let folder = path.parent().unwrap_or(path);
        let kind = if sqlite_full {
            None
        } else {
            write_check(folder)
        };
        storage_problem(kind, sqlite_full, folder).unwrap_or_else(|| error.to_string())
    })
}

/// Open the database for a host command that changes the event data. The
/// writer guard runs first: another computer's copy refuses the command with
/// its code, before the command reads or writes anything (MSW-271). When the
/// host selected a backup folder, every event state transition first writes a
/// backup.
fn open_db(app: &AppHandle) -> Result<Db, String> {
    crate::backup_host::admit_write(&data_directory(app)?, now_secs())
        .map_err(|error| format!("{}: {}", error.code, error.message))?;
    open_db_read(app)
}

/// Open the database for a host command that only reads. Reads keep working
/// on a copy that another computer owns.
fn open_db_read(app: &AppHandle) -> Result<Db, String> {
    let path = database_path(app)?;
    let db = open_data_db(&path)?;
    let failures = app
        .state::<crate::backup_host::BackupRuntime>()
        .failure_sink();
    let hook = path
        .parent()
        .and_then(|data| crate::backup_host::transition_hook(data, failures));
    Ok(match hook {
        Some(hook) => db.with_transition_hook(hook),
        None => db,
    })
}

fn open_store(app: &AppHandle) -> Result<swap_files::BlobStore, String> {
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    Ok(swap_files::BlobStore::new(directory.join("files")))
}

/// Read the frozen E2E clock when the harness sets `MSW_E2E=1`.
///
/// The value lives in the file named by `MSW_E2E_CLOCK`. The test changes the
/// file to move time. A production run never reads the file.
fn e2e_now() -> Option<i64> {
    if std::env::var("MSW_E2E").ok().as_deref() != Some("1") {
        return None;
    }
    let path = std::env::var("MSW_E2E_CLOCK").ok()?;
    std::fs::read_to_string(path)
        .ok()
        .and_then(|value| value.trim().parse().ok())
}

pub(crate) fn now_secs() -> i64 {
    if let Some(now) = e2e_now() {
        return now;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn now_nanos() -> u128 {
    if let Some(now) = e2e_now() {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        return (now as u128) * 1_000_000_000
            + u128::from(SEQUENCE.fetch_add(1, Ordering::Relaxed));
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn current_event(db: &Db) -> Result<Option<EventRecord>, String> {
    let Some(id) =
        MetaRepo::get(db.conn(), "host.current_event").map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    EventRepo::get(db.conn(), &id).map_err(|error| error.to_string())
}

/// The exchange index (0-based) that the event has reached. A round that was
/// opened without offers still counts, so the mission never stays on the
/// previous round.
fn current_exchange_index(db: &Db, event_id: &str) -> Result<u32, String> {
    let assignments =
        AssignmentRepo::list_for_event(db.conn(), event_id).map_err(|error| error.to_string())?;
    let from_assignments = assignments
        .iter()
        .map(|assignment| assignment.round + 1)
        .max()
        .unwrap_or(0);
    let from_rounds = RoundRepo::list_for_event(db.conn(), event_id)
        .map_err(|error| error.to_string())?
        .iter()
        .filter(|round| round.round_no >= 2 && round.status != RoundStatus::Planned)
        .map(|round| round.round_no - 1)
        .max()
        .unwrap_or(0);
    Ok(from_assignments.max(from_rounds))
}

pub(crate) fn read_settings(app: &AppHandle) -> Result<SettingsDto, String> {
    read_settings_at(&settings_path(app)?)
}

fn read_settings_at(path: &Path) -> Result<SettingsDto, String> {
    match fs::read_to_string(path) {
        Ok(contents) => serde_json::from_str(&contents).map_err(|error| error.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(SettingsDto::default()),
        Err(error) => Err(error.to_string()),
    }
}

pub(crate) fn write_settings(app: &AppHandle, settings: &SettingsDto) -> Result<(), String> {
    write_settings_at(&settings_path(app)?, settings)
}

fn write_settings_at(path: &Path, settings: &SettingsDto) -> Result<(), String> {
    validate_settings(settings)?;
    let contents = serde_json::to_string_pretty(settings).map_err(|error| error.to_string())?;
    write_atomic(path, contents.as_bytes()).map_err(|error| error.to_string())
}

/// Replace a file in one step: write a sibling temporary file, flush it to
/// disk, then rename it over the target. A crash or a full disk leaves the
/// old file whole (MSW-147).
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let result = (|| {
        let mut file = fs::File::create(&partial)?;
        std::io::Write::write_all(&mut file, bytes)?;
        file.sync_all()?;
        fs::rename(&partial, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

#[tauri::command]
pub async fn host_settings(app: AppHandle) -> Result<SettingsDto, String> {
    crate::off_main_thread(move || read_settings(&app)).await
}

pub(crate) fn save_settings_values(
    app: AppHandle,
    mut settings: SettingsDto,
) -> Result<SettingsDto, String> {
    let current = read_settings(&app)?;
    settings.copy_bot_fields_from(&current);
    write_settings(&app, &settings)?;
    Ok(settings)
}

impl SettingsDto {
    pub(crate) fn copy_bot_fields_from(&mut self, other: &Self) {
        self.bot_configured = other.bot_configured;
        self.bot_identity = other.bot_identity.clone();
        self.bot_id = other.bot_id.clone();
        self.bot_invite_url = other.bot_invite_url.clone();
        self.bot_owner_id = other.bot_owner_id.clone();
        self.bot_owner_name = other.bot_owner_name.clone();
        self.bot_members_intent = other.bot_members_intent;
        self.token_storage = other.token_storage.clone();
        self.guild_id = other.guild_id.clone();
        self.guild_name = other.guild_name.clone();
        self.announcement_channel_id = other.announcement_channel_id.clone();
        self.announcement_channel_name = other.announcement_channel_name.clone();
        self.reveal_channel_id = other.reveal_channel_id.clone();
        self.reveal_channel_name = other.reveal_channel_name.clone();
        self.host_channel_id = other.host_channel_id.clone();
        self.host_channel_name = other.host_channel_name.clone();
    }
}

fn settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(data_directory(app)?.join("host-settings.json"))
}

fn validate_settings(settings: &SettingsDto) -> Result<(), String> {
    if !matches!(settings.theme.as_str(), "dark" | "light" | "system") {
        return Err("theme must be dark, light, or system".to_string());
    }
    if settings.timezone.trim().is_empty() || settings.timezone.chars().count() > 64 {
        return Err("timezone must be between 1 and 64 characters".to_string());
    }
    if !matches!(
        settings.token_storage.as_str(),
        "keychain" | "session" | "none"
    ) {
        return Err("token_storage must be keychain, session, or none".to_string());
    }
    for (label, value) in [
        ("guild id", &settings.guild_id),
        ("guild name", &settings.guild_name),
        ("announcement channel id", &settings.announcement_channel_id),
        (
            "announcement channel name",
            &settings.announcement_channel_name,
        ),
        ("reveal channel id", &settings.reveal_channel_id),
        ("reveal channel name", &settings.reveal_channel_name),
        ("bot identity", &settings.bot_identity),
        ("bot owner id", &settings.bot_owner_id),
        ("bot owner name", &settings.bot_owner_name),
    ] {
        if value.chars().count() > 200 {
            return Err(format!("{label} must be at most 200 characters"));
        }
    }
    Ok(())
}

fn format_local_time(seconds: i64, timezone: &str) -> String {
    let zone: Tz = timezone.parse().unwrap_or(chrono_tz::UTC);
    let Some(instant) = DateTime::<Utc>::from_timestamp(seconds, 0) else {
        return String::new();
    };
    instant
        .with_timezone(&zone)
        .format("%-d %b, %H:%M")
        .to_string()
}

/// The full form for a detail view or a CSV: the year and the zone.
fn format_full_local_time(seconds: i64, timezone: &str) -> String {
    let zone: Tz = timezone.parse().unwrap_or(chrono_tz::UTC);
    let Some(instant) = DateTime::<Utc>::from_timestamp(seconds, 0) else {
        return String::new();
    };
    instant
        .with_timezone(&zone)
        .format("%Y-%m-%d %H:%M %Z")
        .to_string()
}
#[cfg(test)]
mod tests {
    use super::*;
    use swap_core::{AssignmentStatus, EventState, Membership, Role};
    use swap_db::{PackRecord, PackRepo, ParticipantRepo, PlanRepo, TrackRepo};
    use swap_engine::{generate_schedule, lock_roster, open_seed_round};

    /// The host commands that read the event data. Every other command in this
    /// file opens the gated database, so a second computer's copy refuses it
    /// before it changes anything (MSW-271).
    const READ_ONLY_COMMANDS: &[&str] = &[
        "host_album_art",
        "host_audit_log",
        "host_check_add_person",
        "host_cohosts",
        "host_event_setup",
        "host_export_handover",
        "host_export_keepsakes",
        "host_export_readiness",
        "host_export_reveal_zip",
        "host_export_runbook",
        "host_fill_in_review",
        "host_handover_sheet",
        // D-110: the block lists are read on a read-only computer too.
        "host_list_blocks",
        "host_mission_control",
        "host_pending_late_seeds",
        "host_people",
        "host_plan",
        "host_plan_edit_candidates",
        "host_reveal_package",
    ];

    /// Commands that never open the event database.
    const WITHOUT_DATABASE: &[&str] = &["host_settings"];

    #[test]
    fn only_the_listed_commands_read_without_the_write_guard() {
        let sources = [
            include_str!("host.rs"),
            include_str!("host/audit.rs"),
            include_str!("host/decisions.rs"),
            include_str!("host/dto.rs"),
            include_str!("host/mission.rs"),
            include_str!("host/people.rs"),
            include_str!("host/planner.rs"),
            include_str!("host/proxy.rs"),
            include_str!("host/reveal.rs"),
            include_str!("host/setup.rs"),
        ];
        let mut readers = Vec::new();
        for block in sources
            .iter()
            .flat_map(|source| source.split("#[tauri::command]").skip(1))
        {
            let Some(start) = block.find("pub async fn ") else {
                continue;
            };
            let after = &block[start + "pub async fn ".len()..];
            let name = after.split(['(', '<']).next().unwrap_or("").trim();
            if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            if !block.contains("open_db(") && !block.contains("open_db_read(") {
                assert!(
                    WITHOUT_DATABASE.contains(&name),
                    "{name} must open the gated database"
                );
                continue;
            }
            if block.contains("open_db_read(") {
                readers.push(name.to_string());
            }
        }
        readers.sort();
        let mut expected: Vec<String> = READ_ONLY_COMMANDS
            .iter()
            .map(|name| name.to_string())
            .collect();
        expected.sort();
        assert_eq!(readers, expected);
    }

    // scenario: The app gives a next step when it cannot write its data folder
    #[test]
    fn a_read_only_data_folder_names_the_folder_and_the_permissions() {
        let (_, directory) = test_db("read-only-folder");
        let data = directory.join("data");
        fs::create_dir_all(&data).unwrap();
        let mut permissions = fs::metadata(&data).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o555);
        fs::set_permissions(&data, permissions).unwrap();
        if fs::write(data.join("probe"), b"x").is_ok() {
            // A root user can write anyway; the case does not apply.
            return;
        }
        let error = open_data_db(&data.join("monsquaz.db"))
            .err()
            .expect("a read-only folder refuses the database");
        assert!(error.starts_with(CODE_FOLDER_LOCKED), "{error}");
        assert!(error.contains("folder permissions"), "{error}");
        assert!(error.contains(&data.display().to_string()), "{error}");
    }

    // scenario: The app gives a next step when it cannot write its data folder
    #[test]
    fn a_full_disk_names_the_folder_and_asks_for_disk_space() {
        // /dev/full gives the real "no space left on device" error.
        let full = fs::write("/dev/full", b"x").unwrap_err();
        let folder = Path::new("/data/monsquaz");
        let error = storage_problem(Some(full.kind()), false, folder).unwrap();
        assert!(error.starts_with(CODE_DISK_FULL), "{error}");
        assert!(error.contains("Free some disk space"), "{error}");
        assert!(error.contains("/data/monsquaz"), "{error}");
        let sqlite = storage_problem(None, true, folder).unwrap();
        assert!(sqlite.starts_with(CODE_DISK_FULL), "{sqlite}");
        assert_eq!(storage_problem(None, false, folder), None);
        assert_ne!(CODE_DISK_FULL, CODE_FOLDER_LOCKED);
    }

    // scenario: The app keeps the event after a restart
    #[test]
    fn the_event_is_there_after_a_restart() {
        let (db, directory) = test_db("restart");
        let path = directory.join("test.db");
        create_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        drop(db);
        let reopened = open_data_db(&path).expect("the restart opens the event data");
        let mission = mission_control(&reopened, &SettingsDto::default()).unwrap();
        assert!(!mission.first_run);
        assert_eq!(
            mission.event.map(|event| event.name),
            Some("Winter Swap".to_string())
        );
    }

    // scenario: A new install starts at login by default
    #[test]
    fn a_new_install_starts_at_login_by_default() {
        assert!(SettingsDto::default().start_at_login);
        // A settings file from before this setting keeps the default.
        let old: SettingsDto = serde_json::from_str("{}").unwrap();
        assert!(old.start_at_login);
    }

    // scenario: A new install uses the time zone of the computer
    #[test]
    fn a_new_install_uses_the_computer_time_zone() {
        assert_eq!(
            zone_or_utc(Some("America/New_York".into())),
            "America/New_York"
        );
        assert_eq!(zone_or_utc(Some("Not/A_Zone".into())), "UTC");
        assert_eq!(zone_or_utc(None), "UTC");
        assert_eq!(zone_or_utc(Some("Etc/UTC".into())), "UTC");
        let expected = zone_or_utc(iana_time_zone::get_timezone().ok());
        assert_eq!(SettingsDto::default().timezone, expected);
    }

    pub(super) fn person(
        id: &str,
        role: Role,
        membership: Membership,
    ) -> swap_db::ParticipantRecord {
        swap_db::ParticipantRecord {
            event_id: "e".to_string(),
            user_id: id.to_string(),
            display_name: id.to_string(),
            role,
            membership,
            readiness: swap_core::Readiness::Ready,
            timezone: "Europe/Stockholm".to_string(),
            max_handoffs: 20,
            created_at: 0,
            updated_at: 0,
        }
    }

    // D-117: an old settings file with the removed retention field still reads.
    #[test]
    fn an_old_settings_file_with_retention_days_still_reads() {
        let old: SettingsDto =
            serde_json::from_str("{\"retentionDays\": 30, \"theme\": \"dark\"}").unwrap();
        assert_eq!(old.theme, "dark");
        validate_settings(&old).unwrap();
    }

    #[test]
    fn the_default_settings_are_valid() {
        validate_settings(&SettingsDto::default()).unwrap();
    }

    #[test]
    fn bad_settings_are_refused() {
        let invalid_theme = SettingsDto {
            theme: "neon".to_string(),
            ..SettingsDto::default()
        };
        assert!(validate_settings(&invalid_theme).is_err());

        let invalid_timezone = SettingsDto {
            timezone: " ".to_string(),
            ..SettingsDto::default()
        };
        assert!(validate_settings(&invalid_timezone).is_err());
    }

    #[test]
    fn ui_settings_cannot_change_bot_owned_fields() {
        let stored = SettingsDto {
            bot_configured: true,
            bot_identity: "Monsquaz Bot (900)".to_string(),
            token_storage: "keychain".to_string(),
            guild_id: "10".to_string(),
            guild_name: "Night Shift".to_string(),
            announcement_channel_id: "11".to_string(),
            reveal_channel_id: "12".to_string(),
            ..SettingsDto::default()
        };
        let mut proposed = SettingsDto {
            bot_configured: false,
            bot_identity: "forged".to_string(),
            token_storage: "none".to_string(),
            guild_id: "99".to_string(),
            ..SettingsDto::default()
        };

        proposed.copy_bot_fields_from(&stored);

        assert!(proposed.bot_configured);
        assert_eq!(proposed.bot_identity, "Monsquaz Bot (900)");
        assert_eq!(proposed.token_storage, "keychain");
        assert_eq!(proposed.guild_id, "10");
        assert_eq!(proposed.announcement_channel_id, "11");
        assert_eq!(proposed.reveal_channel_id, "12");
    }

    // scenario: The bot token is never shown again
    #[test]
    fn the_settings_payload_has_no_secret_field() {
        let json = serde_json::to_string(&SettingsDto::default()).unwrap();
        assert!(json.contains("\"botConfigured\""));
        // D-117: files stay until the host deletes them; no retention field.
        assert!(!json.contains("\"retentionDays\""));
        assert!(json.contains("\"tokenStorage\""));
        assert!(!json.contains("\"token\""));
        assert!(!json.contains("secret"));
    }

    pub(super) fn test_db(name: &str) -> (Db, PathBuf) {
        let directory = std::env::temp_dir().join(format!("monsquaz-{name}-{}", now_nanos()));
        fs::create_dir_all(&directory).unwrap();
        let db = Db::open(directory.join("test.db")).unwrap();
        (db, directory)
    }

    fn ensure_seed_round(db: &Db, event_id: &str) {
        let Ok(event) = EventRepo::get(db.conn(), event_id) else {
            return;
        };
        let Some(event) = event else {
            return;
        };
        if event.state != EventState::Draft {
            return;
        }
        if PackRepo::get_for_event(db.conn(), event_id)
            .unwrap()
            .is_none()
        {
            PackRepo::insert(
                db.conn(),
                &PackRecord {
                    id: "pack-test".to_string(),
                    event_id: event_id.to_string(),
                    filename: "pack.zip".to_string(),
                    sha256: swap_files::sha256_hex(b"test-pack"),
                    size: 9,
                    storage_path: "blobs/test-pack".to_string(),
                    created_at: 100,
                    locked_at: None,
                },
            )
            .unwrap();
        }
        let now = now_secs();
        open_seed_round(db, event_id, now + 7 * 24 * 60 * 60, None, now).unwrap();
    }

    pub(super) fn seed_person(db: &Db, event_id: &str, id: &str, name: &str) {
        ensure_seed_round(db, event_id);
        ParticipantRepo::upsert(
            db.conn(),
            &swap_db::ParticipantRecord {
                event_id: event_id.to_string(),
                user_id: id.to_string(),
                display_name: name.to_string(),
                role: Role::Participant,
                membership: Membership::Seeded,
                readiness: swap_core::Readiness::Ready,
                timezone: "Europe/Stockholm".to_string(),
                max_handoffs: 20,
                created_at: 100,
                updated_at: 100,
            },
        )
        .unwrap();
    }

    pub(super) fn seed_track(db: &Db, event_id: &str, code: &str, owner: &str) {
        ensure_seed_round(db, event_id);
        TrackRepo::insert(
            db.conn(),
            &swap_db::TrackRecord {
                event_id: event_id.to_string(),
                code: code.to_string(),
                owner_id: owner.to_string(),
                state: swap_core::TrackState::Seeded,
                created_at: 100,
            },
        )
        .unwrap();
    }

    // MSW-147: a settings save replaces the file instead of rewriting it in
    // place, so a crash mid-write cannot leave a truncated file. A hard link
    // to the old file keeps the old bytes only after a replace.
    #[cfg(unix)]
    #[test]
    fn a_settings_save_replaces_the_file_in_one_step() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("host-settings.json");
        let old = SettingsDto::default();
        write_settings_at(&path, &old).unwrap();
        let before = fs::read_to_string(&path).unwrap();
        let link = directory.path().join("old-settings.json");
        fs::hard_link(&path, &link).unwrap();

        let new = SettingsDto {
            theme: if old.theme == "dark" { "light" } else { "dark" }.to_string(),
            ..SettingsDto::default()
        };
        write_settings_at(&path, &new).unwrap();
        assert_eq!(fs::read_to_string(&link).unwrap(), before);
        let saved: SettingsDto = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.theme, new.theme);
        assert!(!directory.path().join("host-settings.json.partial").exists());
    }

    // scenario: A failed settings save keeps the old settings
    #[test]
    fn a_stop_during_a_settings_save_keeps_the_old_settings_after_a_restart() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("host-settings.json");
        let old = SettingsDto {
            theme: "light".to_string(),
            ..SettingsDto::default()
        };
        write_settings_at(&path, &old).unwrap();
        // The app stopped after it wrote part of the new file.
        fs::write(
            directory.path().join("host-settings.json.partial"),
            b"{\"theme\": \"da",
        )
        .unwrap();
        let restarted = read_settings_at(&path).unwrap();
        assert_eq!(restarted.theme, "light");
        // The next save replaces the leftover partial file.
        let new = SettingsDto {
            theme: "dark".to_string(),
            ..SettingsDto::default()
        };
        write_settings_at(&path, &new).unwrap();
        assert_eq!(read_settings_at(&path).unwrap().theme, "dark");
    }

    // scenario: A failed settings save keeps the old settings
    #[test]
    fn a_failed_settings_save_keeps_the_old_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("host-settings.json");
        write_settings_at(&path, &SettingsDto::default()).unwrap();
        let before = fs::read_to_string(&path).unwrap();
        // A directory in the place of the temporary file makes the write fail.
        fs::create_dir(directory.path().join("host-settings.json.partial")).unwrap();
        let new = SettingsDto {
            theme: "dark".to_string(),
            ..SettingsDto::default()
        };
        assert!(write_settings_at(&path, &new).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }

    /// Build a 40-participant event with `rounds` exchange rounds. The host
    /// commands create the state; the harness only measures the loads.
    pub(super) fn synthetic_event(db: &Db, rounds: u32) -> String {
        let created = create_host_event(
            db,
            EventDraftDto {
                name: "Measured Event".to_string(),
                rounds: Some(rounds),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        for index in 0..40 {
            let id = format!("u-{index:02}");
            seed_person(db, &event_id, &id, &format!("Person {index:02}"));
            seed_track(db, &event_id, &format!("T{index:02}"), &id);
        }
        let now = now_secs();
        lock_roster(db, &event_id, now).unwrap();
        generate_schedule(db, &event_id, now + 1).unwrap();
        swap_engine::start_event(db, &event_id, now + 2).unwrap();
        if rounds > 1 {
            // Direct rows keep the measurement about reads, not about
            // opening nine rounds through Discord delivery. Rounds 2..N-1 are
            // submitted; the last round is live, so the queue and the round
            // rows have work to do.
            let plan = PlanRepo::latest(db.conn(), &event_id)
                .unwrap()
                .expect("the generated plan is current");
            let planned = PlanRepo::list_assignments(db.conn(), &event_id, plan.version).unwrap();
            let last = planned.iter().map(|row| row.round).max().unwrap_or(0);
            for row in &planned {
                let live = row.round == last;
                AssignmentRepo::insert(
                    db.conn(),
                    &swap_db::AssignmentRecord {
                        id: format!("assign-{}-{}", row.round, row.track_code),
                        event_id: event_id.clone(),
                        track_code: row.track_code.clone(),
                        participant_id: row.participant_id.clone(),
                        round: row.round,
                        status: if live {
                            AssignmentStatus::Offered
                        } else {
                            AssignmentStatus::Submitted
                        },
                        offered_at: now + 3,
                        claimed_at: None,
                        due_at: Some(now + 3 + 86_400),
                        submitted_at: if live { None } else { Some(now + 4) },
                        created_at: now + 3,
                        updated_at: now + 3,
                        extension_secs: 0,
                        claim_deadline_at: Some(now + 3 + 3_600),
                        late_by_host: false,
                    },
                )
                .unwrap();
            }
        }
        event_id
    }

    /// Three seeded people, a locked roster, a plan, and an open first round.
    pub(super) fn running_event(name: &str, policy: &str) -> (Db, PathBuf, String) {
        let (db, directory) = test_db(name);
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Mid-event".to_string(),
                rounds: Some(2),
                handoff_policy: policy.to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        for (id, name) in [("u-ana", "Ana"), ("u-bo", "Bo"), ("u-cy", "Cy")] {
            seed_person(&db, &event_id, id, name);
        }
        for (code, owner) in [("SAA", "u-ana"), ("SBB", "u-bo"), ("SCC", "u-cy")] {
            seed_track(&db, &event_id, code, owner);
        }
        let now = now_secs();
        lock_roster(&db, &event_id, now).unwrap();
        generate_schedule(&db, &event_id, now + 1).unwrap();
        (db, directory, event_id)
    }
}
