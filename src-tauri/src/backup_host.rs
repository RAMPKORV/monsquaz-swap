//! Host commands for backups, the restore wizard, and the single-writer guard.
//!
//! The backup folder path stays in the main process (`backup.json` in the app
//! data folder). The UI receives only the folder display name and opaque
//! backup ids. Error messages pass through `redact` so that no absolute path
//! crosses IPC.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use swap_db::backup::{
    self, BackupKind, BackupOutcome, BackupTarget, DAILY_INTERVAL_SECS, Manifest, Retention,
    Staleness,
};
use swap_db::writer::{self, WriterFence, WriterState};
use swap_db::{AuditRepo, Db, MetaRepo, TransitionHook, restore_recovery};
use swap_discord::{DiscordChannelId, DiscordPort};
use swap_engine::writer_lease::{self, LeaseError, Renewal};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

const CONFIG_FILE: &str = "backup.json";
const MACHINE_ID_FILE: &str = "machine-id";
const DB_FILE: &str = "monsquaz.db";
/// The OS advisory lock file next to the database.
const DB_LOCK_FILE: &str = "monsquaz.db.lock";
/// A Discord lease heartbeat that has failed for this long stops the bot. The
/// bot stops before another computer can see the lease as stale.
const LEASE_GRACE_SECS: i64 = writer::STALE_AFTER_SECS - 2 * writer::HEARTBEAT_SECS;
const BLOB_DIR: &str = "files";
const PRE_RESTORE_DIR: &str = "pre-restore";

pub(crate) const CODE_FOLDER: &str = "MSW-BACKUP-001";
pub(crate) const CODE_DAMAGED: &str = "MSW-BACKUP-002";
pub(crate) const CODE_WRITE: &str = "MSW-BACKUP-003";
pub(crate) const CODE_CONFIRM: &str = "MSW-BACKUP-004";
pub(crate) const CODE_BOT_LOCK: &str = "MSW-BACKUP-005";
pub(crate) const CODE_NEWER_APP: &str = "MSW-BACKUP-007";
pub(crate) const CODE_RESTORE_AUDIT: &str = "MSW-BACKUP-006";
pub(crate) const CODE_RESTORE_CHECK: &str = "MSW-BACKUP-008";

/// A command error for the host UI: host copy, a stable code, and technical
/// detail that stays secondary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostError {
    pub code: String,
    pub message: String,
    pub detail: Option<String>,
}

impl HostError {
    fn folder(detail: impl Into<String>) -> Self {
        Self {
            code: CODE_FOLDER.to_string(),
            message: "The app cannot read the backup folder. Connect the drive, then choose Retry. If the folder moved, choose Change folder. The app did not change your event data while the backup fails.".to_string(),
            detail: Some(detail.into()),
        }
    }

    fn damaged(_detail: impl Into<String>) -> Self {
        Self {
            code: CODE_DAMAGED.to_string(),
            message: "The app cannot use this backup. One file is damaged. The app did not change your event data. Choose another backup, then choose Check backup.".to_string(),
            detail: Some("The backup has a file or record that the app cannot read.".to_string()),
        }
    }

    fn write(detail: impl Into<String>) -> Self {
        Self {
            code: CODE_WRITE.to_string(),
            message: "The app could not write the backup. The app did not change your event data. Check that the drive is connected and has free space, and that the folder is writable. Then choose Back up now.".to_string(),
            detail: Some(detail.into()),
        }
    }

    fn full_drive(detail: impl Into<String>) -> Self {
        Self {
            code: CODE_WRITE.to_string(),
            message: "The app could not write the backup. The app did not change your event data. The backup drive is full. Free disk space, then choose Back up now.".to_string(),
            detail: Some(detail.into()),
        }
    }

    fn restore(detail: impl Into<String>) -> Self {
        Self {
            code: CODE_WRITE.to_string(),
            message: "The app could not restore the backup. The bot is off. The app did not change your event data. Check that the drive is connected and has free space, and that the folder is writable. Then choose Check backup.".to_string(),
            detail: Some(detail.into()),
        }
    }

    fn restore_full(detail: impl Into<String>) -> Self {
        Self {
            code: CODE_WRITE.to_string(),
            message: "The app could not restore the backup. The bot is off. The app did not change your event data. The app data drive is full. Free disk space on this computer, then choose Check backup.".to_string(),
            detail: Some(detail.into()),
        }
    }

    fn newer_app(detail: impl Into<String>) -> Self {
        Self {
            code: CODE_NEWER_APP.to_string(),
            message: "This backup was made by a newer app version. This app cannot restore it. Update Monsquaz Swap and restart it. Then choose Check backup.".to_string(),
            detail: Some(detail.into()),
        }
    }

    fn applied_audit(detail: impl Into<String>) -> Self {
        Self {
            code: CODE_RESTORE_AUDIT.to_string(),
            message: "The restore applied the backup, but the app could not write the audit entry. The event data now matches the backup. The bot is off. Choose Reconnect bot.".to_string(),
            detail: Some(detail.into()),
        }
    }

    fn purge(detail: impl Into<String>) -> Self {
        Self {
            code: CODE_WRITE.to_string(),
            message: "The app could not delete every backup. Check that the drive is connected and has free space, and that the folder is writable. Then choose Delete all backups.".to_string(),
            detail: Some(detail.into()),
        }
    }

    fn delete(detail: impl Into<String>) -> Self {
        Self {
            code: CODE_WRITE.to_string(),
            message: "The app could not delete the backup. Check that the drive is connected and has free space, and that the folder is writable. Then choose Delete.".to_string(),
            detail: Some(detail.into()),
        }
    }

    fn confirmation(word: &str) -> Self {
        Self {
            code: CODE_CONFIRM.to_string(),
            message: format!("Type {word} in capital letters to continue."),
            detail: None,
        }
    }

    fn bot_lock(detail: impl Into<String>) -> Self {
        Self {
            code: CODE_BOT_LOCK.to_string(),
            message: "The app could not check where the bot runs. If you stopped the other bot, wait 5 minutes, then choose Check again. Take over only if you cannot wait.".to_string(),
            detail: Some(detail.into()),
        }
    }

    fn no_folder() -> Self {
        Self {
            code: CODE_FOLDER.to_string(),
            message: "No backup folder is selected. Choose a folder first.".to_string(),
            detail: None,
        }
    }
}

impl std::fmt::Display for HostError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

/// The last automatic or manual backup failure, kept in process memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFailureDto {
    pub at: i64,
    pub code: String,
    pub message: String,
    pub detail: Option<String>,
}

type FailureSink = Arc<Mutex<Option<BackupFailureDto>>>;

/// Process state: the folder that the restore wizard reads from, the time this
/// computer lost the bot lock, and the last backup failure.
#[derive(Default)]
pub struct BackupRuntime {
    restore_source: Mutex<Option<PathBuf>>,
    lost_lock_at: Mutex<Option<i64>>,
    last_failure: FailureSink,
    /// The fence of the bot that this process started last.
    fence: Mutex<Option<WriterFence>>,
    /// The last successful Discord lease write.
    lease_renewed_at: Mutex<Option<i64>>,
}

impl BackupRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn failure_sink(&self) -> FailureSink {
        self.last_failure.clone()
    }
}

fn record_failure(sink: &FailureSink, at: i64, error: &HostError) {
    *sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(BackupFailureDto {
        at,
        code: error.code.clone(),
        message: error.message.clone(),
        detail: error.detail.clone(),
    });
}

fn clear_failure(sink: &FailureSink) {
    *sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct BackupConfig {
    folder: Option<PathBuf>,
    keep_transition: usize,
    keep_daily: usize,
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self {
            folder: None,
            keep_transition: backup::DEFAULT_KEEP_TRANSITION,
            keep_daily: backup::DEFAULT_KEEP_DAILY,
        }
    }
}

impl BackupConfig {
    fn root(&self) -> Option<PathBuf> {
        self.folder.as_deref().map(backup::backup_root)
    }

    fn retention(&self) -> Retention {
        Retention {
            keep_transition: self.keep_transition,
            keep_daily: self.keep_daily,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupEventDto {
    name: String,
    state: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupItemDto {
    id: String,
    kind: String,
    created_at: i64,
    complete: bool,
    events: Vec<BackupEventDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriterDto {
    /// `free`, `own`, or `foreign`.
    state: String,
    heartbeat_at: Option<i64>,
    lost_lock_at: Option<i64>,
    /// The short label of the computer that owns the event (MSW-271).
    owner_name: Option<String>,
    /// The copy that is ahead of this one, when the folder names it.
    newer_copy: Option<NewerCopyDto>,
}

/// The newer copy that the folder stamp names (MSW-271).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewerCopyDto {
    owner_name: String,
    last_seen: i64,
    sequence: i64,
    /// The newest backup that reaches the newer copy. When it is set, the
    /// host can reload the owner's copy instead of waiting for a takeover.
    backup_id: Option<String>,
}

/// The wire shape of one writer state. The Backups card, the mission pill, and
/// the read-only banner read it through this one function (MSW-207, MSW-271).
pub(crate) fn writer_dto(
    state: WriterState,
    lost_lock_at: Option<i64>,
    newer_copy: Option<NewerCopyDto>,
) -> WriterDto {
    match state {
        WriterState::Free => WriterDto {
            state: "free".to_string(),
            heartbeat_at: None,
            lost_lock_at: None,
            owner_name: None,
            newer_copy,
        },
        WriterState::Own => WriterDto {
            state: "own".to_string(),
            heartbeat_at: None,
            lost_lock_at: None,
            owner_name: None,
            newer_copy,
        },
        WriterState::Foreign(lock) => WriterDto {
            state: "foreign".to_string(),
            heartbeat_at: Some(lock.heartbeat_at),
            lost_lock_at,
            owner_name: Some(lock.machine_label()),
            newer_copy,
        },
    }
}

/// The newer copy from the folder stamp, with the backup that can reload it.
pub(crate) fn newer_copy_dto(
    conn: &swap_db::Connection,
    root: Option<&Path>,
) -> Option<NewerCopyDto> {
    let root = root?;
    let copy = writer::newer_copy(conn, root).ok()??;
    Some(NewerCopyDto {
        owner_name: copy.machine_label(),
        last_seen: copy.at,
        sequence: copy.audit_last_id,
        backup_id: reload_source(root, copy.audit_last_id),
    })
}

/// The newest backup that reaches `sequence`. A reload of that backup keeps
/// the current database in `pre-restore`, so the host loses nothing.
pub(crate) fn reload_source(root: &Path, sequence: i64) -> Option<String> {
    let mut entries: Vec<_> = backup::list_backups(root)
        .ok()?
        .into_iter()
        .filter(|entry| {
            entry
                .manifest
                .as_ref()
                .is_some_and(|manifest| manifest.ledger.audit_last_id >= sequence)
        })
        .collect();
    entries.sort_by_key(|entry| entry.manifest.as_ref().map(|manifest| manifest.created_at));
    entries.last().map(|entry| entry.id.clone())
}

/// The bot lock for a screen that is not the Backups card. The mission pill
/// must name the holder on first paint, before Settings has opened (MSW-207).
pub(crate) fn writer_snapshot(app: &AppHandle, conn: &swap_db::Connection) -> Option<WriterDto> {
    let data = data_dir(app).ok()?;
    let config = read_config(&data);
    let me = machine_id(&data).ok()?;
    let state = writer::check(conn, config.root().as_deref(), &me, crate::host::now_secs()).ok()?;
    let newer_copy = newer_copy_dto(conn, config.root().as_deref());
    Some(writer_dto(state, None, newer_copy))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupStatusDto {
    folder_name: Option<String>,
    folder_error: Option<HostError>,
    last_failure: Option<BackupFailureDto>,
    checked_at: i64,
    keep_transition: usize,
    keep_daily: usize,
    backups: Vec<BackupItemDto>,
    writer: WriterDto,
    restore_check: Option<RestoreCheckDto>,
}

/// The restore check after a restore during an event (D-090).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreCheckDto {
    /// `waiting`, `blocked`, `others` (the host chose "Send to the others"
    /// and some people still wait), or `finished`.
    state: &'static str,
    backup_at: Option<i64>,
    /// `offline`, `no_access`, `unreadable`, `partial`, or `other_bot`.
    blocked_reason: Option<String>,
    /// The people the bot has not read yet.
    unread_participants: usize,
    summary: Option<restore_recovery::RecoverySummary>,
    summary_text: Option<String>,
    /// The tracks whose rebuilt latest version differs from the backup. The
    /// host chooses which version is current (MSW-272).
    reconciliation: Vec<restore_recovery::TrackDelta>,
}

fn restore_check(conn: &swap_db::Connection) -> Result<Option<RestoreCheckDto>, swap_db::DbError> {
    if let Some(pending) = restore_recovery::pending(conn)? {
        let blocked = pending.blocked.as_ref();
        return Ok(Some(RestoreCheckDto {
            state: match (pending.send_to_others, blocked.is_some()) {
                (true, _) => "others",
                (false, true) => "blocked",
                (false, false) => "waiting",
            },
            backup_at: Some(pending.backup_at),
            blocked_reason: blocked.map(|block| block.reason.clone()),
            unread_participants: blocked.map_or(0, |block| block.participants),
            summary: None,
            summary_text: None,
            reconciliation: Vec::new(),
        }));
    }
    Ok(restore_recovery::last(conn)?
        .filter(|last| last.checked)
        .map(|last| {
            let live = swap_engine::restore_recovery::reconciliation(conn).unwrap_or_default();
            RestoreCheckDto {
                state: "finished",
                backup_at: Some(last.backup_at),
                blocked_reason: None,
                unread_participants: 0,
                summary_text: Some(swap_engine::restore_recovery::summary_text(
                    &last.summary,
                    &live,
                )),
                summary: Some(last.summary),
                reconciliation: live,
            }
        }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSourceDto {
    folder_name: Option<String>,
    backups: Vec<BackupItemDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePreviewDto {
    id: String,
    kind: String,
    created_at: i64,
    app_version: String,
    files: usize,
    events: Vec<BackupEventDto>,
    /// `none`, `same`, `older`, `newer`, or `diverged`.
    staleness: String,
    /// Every change that the restore removes, grouped for the host. Its length
    /// is the count that the dialog states (MSW-272).
    loss: backup::LossReport,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreDoneDto {
    events: Vec<BackupEventDto>,
    kept_previous: bool,
    /// The bot sends nothing until it reads its own DMs (D-090).
    check_pending: bool,
}

fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|_| "the app's own data is not available".to_string())?;
    std::fs::create_dir_all(&directory)
        .map_err(|_| "the app's own data is not writable".to_string())?;
    Ok(directory)
}

fn read_config(data: &Path) -> BackupConfig {
    std::fs::read(data.join(CONFIG_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_config(data: &Path, config: &BackupConfig) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(config).map_err(|error| error.to_string())?;
    crate::host::write_atomic(&data.join(CONFIG_FILE), &json).map_err(|error| error.to_string())
}

fn machine_id(data: &Path) -> Result<String, String> {
    writer::load_or_create_machine_id(&data.join(MACHINE_ID_FILE))
        .map_err(|error| format!("the machine id is not available: {error}"))
}

/// Replace every known absolute path in a message with a neutral label.
fn redact(message: impl ToString, data: &Path, folder: Option<&Path>) -> String {
    let mut text = message.to_string();
    let mut paths: Vec<(String, &str)> = vec![(data.display().to_string(), "the app's own data")];
    if let Some(folder) = folder {
        paths.push((folder.display().to_string(), "the backup folder"));
    }
    // Replace the longest path first, so a nested path is not cut in half.
    paths.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
    for (path, label) in paths {
        if !path.is_empty() {
            text = text.replace(&path, label);
        }
    }
    text
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| "Selected folder".to_string())
}

fn map_folder_error(error: backup::BackupError, data: &Path, folder: Option<&Path>) -> HostError {
    match error {
        backup::BackupError::Confirmation(word) => HostError::confirmation(word),
        other => HostError::folder(redact(other, data, folder)),
    }
}

fn is_full_drive(error: &std::io::Error) -> bool {
    error.raw_os_error() == Some(28) || {
        let text = error.to_string().to_lowercase();
        text.contains("no space") || text.contains("disk full")
    }
}

fn map_create_error(error: backup::BackupError, data: &Path, folder: Option<&Path>) -> HostError {
    match error {
        backup::BackupError::Confirmation(word) => HostError::confirmation(word),
        backup::BackupError::Io(error) if is_full_drive(&error) => {
            HostError::full_drive(redact(error, data, folder))
        }
        other => HostError::write(redact(other, data, folder)),
    }
}

fn map_preview_error(error: backup::BackupError, data: &Path, folder: Option<&Path>) -> HostError {
    match error {
        backup::BackupError::Confirmation(word) => HostError::confirmation(word),
        backup::BackupError::NotFound | backup::BackupError::InvalidId => HostError::folder(
            "The backup is no longer in the folder. Choose another backup, then choose Check backup.",
        ),
        backup::BackupError::Io(error) => HostError::folder(redact(error, data, folder)),
        backup::BackupError::SchemaTooNew { .. } | backup::BackupError::UnsupportedFormat(_) => {
            HostError::newer_app("The backup format is newer than this app supports.")
        }
        other => HostError::damaged(redact(other, data, folder)),
    }
}

fn map_restore_error(error: backup::BackupError, data: &Path, folder: Option<&Path>) -> HostError {
    match error {
        backup::BackupError::Confirmation(word) => HostError::confirmation(word),
        backup::BackupError::NotFound | backup::BackupError::InvalidId => HostError::folder(
            "The backup is no longer in the folder. Choose another backup, then choose Check backup.",
        ),
        backup::BackupError::Io(error) if is_full_drive(&error) => {
            HostError::restore_full(redact(error, data, folder))
        }
        backup::BackupError::Io(error) => HostError::restore(redact(error, data, folder)),
        backup::BackupError::Db(error) => HostError::restore(redact(error, data, folder)),
        backup::BackupError::Sqlite(error) => HostError::restore(redact(error, data, folder)),
        backup::BackupError::AppliedAudit(error) => {
            HostError::applied_audit(redact(error, data, folder))
        }
        other => HostError::damaged(redact(other, data, folder)),
    }
}

fn map_purge_error(error: backup::BackupError, data: &Path, folder: Option<&Path>) -> HostError {
    match error {
        backup::BackupError::Confirmation(word) => HostError::confirmation(word),
        other => HostError::purge(redact(other, data, folder)),
    }
}

fn map_delete_error(error: backup::BackupError, data: &Path, folder: Option<&Path>) -> HostError {
    match error {
        backup::BackupError::NotFound | backup::BackupError::InvalidId => {
            HostError::folder("The backup is no longer in the folder. Choose Check again.")
        }
        backup::BackupError::Complete => HostError::folder(
            "The app can only delete an incomplete backup. The app did not change the backup.",
        ),
        other => HostError::delete(redact(other, data, folder)),
    }
}

fn map_writer_error(error: writer::WriterError, data: &Path, folder: Option<&Path>) -> HostError {
    match error {
        writer::WriterError::Confirmation => HostError::confirmation(writer::TAKEOVER_CONFIRMATION),
        other => HostError::bot_lock(redact(other, data, folder)),
    }
}

fn events(manifest: &Manifest) -> Vec<BackupEventDto> {
    manifest
        .events
        .iter()
        .map(|event| BackupEventDto {
            name: event.name.clone(),
            state: event.state.clone(),
        })
        .collect()
}

fn items(root: &Path) -> Result<Vec<BackupItemDto>, backup::BackupError> {
    Ok(backup::list_backups(root)?
        .into_iter()
        .map(|entry| match entry.manifest {
            Some(manifest) => BackupItemDto {
                id: entry.id,
                kind: manifest.kind.as_str().to_string(),
                created_at: manifest.created_at,
                complete: true,
                events: events(&manifest),
            },
            None => BackupItemDto {
                kind: entry.id.split('-').nth(1).unwrap_or("unknown").to_string(),
                id: entry.id,
                created_at: 0,
                complete: false,
                events: Vec::new(),
            },
        })
        .collect())
}

/// Take one backup now. Returns `None` when no backup folder is selected.
fn run_backup(
    data: &Path,
    db: &Db,
    kind: BackupKind,
    now: i64,
) -> Result<Option<BackupOutcome>, HostError> {
    let config = read_config(data);
    let Some(root) = config.root() else {
        return Ok(None);
    };
    let blob_root = data.join(BLOB_DIR);
    backup::create_backup(
        db,
        &BackupTarget {
            root: &root,
            blob_root: &blob_root,
            app_version: env!("CARGO_PKG_VERSION"),
        },
        kind,
        now,
        config.retention(),
    )
    .map(Some)
    .map_err(|error| map_create_error(error, data, config.folder.as_deref()))
}

/// The pre-transition backup hook for a host command database handle. `None`
/// when the host has not selected a backup folder.
pub(crate) fn transition_hook(data: &Path, failures: FailureSink) -> Option<TransitionHook> {
    read_config(data).folder.as_ref()?;
    let data = data.to_path_buf();
    Some(Box::new(move |db: &Db, _event_id: &str| {
        let now = crate::host::now_secs();
        match run_backup(&data, db, BackupKind::Transition, now) {
            Ok(_) => {
                clear_failure(&failures);
                Ok(())
            }
            Err(error) => {
                record_failure(&failures, now, &error);
                Err(format!("{}: {}", error.code, error.message))
            }
        }
    }))
}

/// OS advisory locks that this process holds, one for each database.
/// shortcut: the lock stays until the process exits, upgrade when one process must hand the bot to another process on the same computer.
static DB_LOCKS: Mutex<Vec<(PathBuf, std::fs::File)>> = Mutex::new(Vec::new());

/// Hold an OS advisory lock on a file next to the database, so that a second
/// app process on this computer cannot run the bot on the same data.
fn hold_db_lock(data: &Path) -> Result<(), String> {
    let path = data.join(DB_LOCK_FILE);
    let mut held = DB_LOCKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if held.iter().any(|(candidate, _)| candidate == &path) {
        return Ok(());
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|error| redact(error, data, None))?;
    match file.try_lock() {
        Ok(()) => {
            held.push((path, file));
            Ok(())
        }
        Err(std::fs::TryLockError::WouldBlock) => Err(format!(
            "{CODE_BOT_LOCK}: Another Monsquaz Swap app on this computer runs the bot for this data. Close the other app, then choose Reconnect bot."
        )),
        Err(std::fs::TryLockError::Error(error)) => Err(redact(error, data, None)),
    }
}

fn start_message(error: writer::WriterError, data: &Path, folder: Option<&Path>) -> String {
    match error {
        writer::WriterError::Foreign(_) => foreign_message(),
        other => redact(other, data, folder),
    }
}

/// The bot-only refusal: another computer runs the bot on this event.
fn foreign_message() -> String {
    format!(
        "{CODE_BOT_LOCK}: Another computer runs the bot. The app keeps the bot off on this computer. If you stopped the other bot, wait 5 minutes, then choose Check again. Take over only if you cannot wait. Then choose Reconnect bot to start the bot."
    )
}

/// Refuse to start the bot when another machine has a fresh heartbeat.
/// Otherwise record this machine as the writer with a new epoch.
pub(crate) fn claim_writer(data: &Path, now: i64) -> Result<WriterFence, String> {
    let config = read_config(data);
    let root = config.root();
    let me = machine_id(data)?;
    let db = Db::open(data.join(DB_FILE)).map_err(|error| redact(error, data, None))?;
    let epoch = writer::claim(db.conn(), root.as_deref(), &me, now)
        .map_err(|error| start_message(error, data, config.folder.as_deref()))?;
    Ok(WriterFence::new(&me, root, epoch))
}

/// [`claim_writer`] that also reads and writes the Discord lease. A fresh
/// lease from another computer refuses the start.
pub(crate) async fn claim_writer_with_lease(
    data: &Path,
    now: i64,
    discord: &dyn DiscordPort,
    channel: &DiscordChannelId,
) -> Result<WriterFence, String> {
    let config = read_config(data);
    let root = config.root();
    let me = machine_id(data)?;
    let (previous, next) =
        lease_tokens(data, &me).map_err(|error| redact(error, data, config.folder.as_deref()))?;
    let (epoch, written) = writer_lease::acquire(
        discord,
        channel,
        &me,
        (previous.as_deref(), &next),
        now,
        |lease| {
            let db = Db::open(data.join(DB_FILE))?;
            writer::record_discord_lease(db.conn(), lease)?;
            let epoch = writer::claim(db.conn(), root.as_deref(), &me, now)?;
            writer::store_lease_token(db.conn(), &me, &next)?;
            Ok(epoch)
        },
    )
    .await
    .map_err(|error| match error {
        LeaseError::Writer(error) => start_message(error, data, config.folder.as_deref()),
        LeaseError::Discord(error) => format!(
            "{CODE_BOT_LOCK}: The app cannot read from Discord which computer runs the bot ({error}). Check the connection, then choose Reconnect bot."
        ),
    })?;
    record_lease(data, &written);
    Ok(WriterFence::new(&me, root, epoch))
}

/// The lease id of the last claim of this machine, and a new random lease id
/// for the next claim.
fn lease_tokens(data: &Path, me: &str) -> Result<(Option<String>, String), writer::WriterError> {
    let db = Db::open(data.join(DB_FILE))?;
    Ok((
        writer::read_lease_token(db.conn(), me)?,
        writer::new_lease_token()?,
    ))
}

/// Keep the lease that the app just wrote or read. The fence reads it.
fn record_lease(data: &Path, lease: &writer::WriterLock) {
    if let Err(error) = Db::open(data.join(DB_FILE))
        .map_err(writer::WriterError::from)
        .and_then(|db| writer::record_discord_lease(db.conn(), Some(lease)))
    {
        eprintln!(
            "the bot status copy was not saved: {}",
            redact(error, data, None)
        );
    }
}

/// Run one future to completion on a helper thread with its own runtime. The
/// caller can be a plain thread or a runtime worker.
#[cfg(feature = "live")]
fn block_on_helper<T: Send>(
    future: impl std::future::Future<Output = T> + Send,
) -> Result<T, String> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map(|runtime| runtime.block_on(future))
                    .map_err(|error| error.to_string())
            })
            .join()
            .map_err(|_| "the check of where the bot runs stopped".to_string())?
    })
}

/// The single-writer guard before the gateway connects: the OS lock on the
/// database, the bot lock copies, and the Discord lease in the alert channel.
/// Returns the database for the bot, with the fence installed.
#[cfg(feature = "live")]
pub(crate) fn open_as_writer(
    app: &AppHandle,
    data: &Path,
    token: &str,
    alert_channel: Option<&str>,
) -> Result<Db, String> {
    hold_db_lock(data)?;
    let now = crate::host::now_secs();
    let channel = crate::host::read_settings(app)
        .ok()
        .and_then(|settings| lease_channel(&settings))
        .or_else(|| {
            alert_channel
                .map(str::trim)
                .filter(|channel| !channel.is_empty())
                .map(DiscordChannelId::new)
        });
    let fence = match channel {
        Some(channel) => block_on_helper(async {
            let discord =
                swap_discord::HttpDiscordPort::new(token).map_err(|error| error.to_string())?;
            claim_writer_with_lease(data, now, &discord, &channel).await
        })??,
        None => claim_writer(data, now)?,
    };
    let runtime = app.state::<BackupRuntime>();
    *runtime
        .fence
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(fence.clone());
    *runtime
        .lease_renewed_at
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(now);
    Db::open(data.join(DB_FILE))
        .map(|db| db.with_writer_fence(fence))
        .map_err(|error| redact(error, data, None))
}

/// The channel for the Discord lease and host alerts: the private host channel
/// when one is mapped, otherwise the announcement channel.
pub(crate) fn lease_channel(settings: &crate::host::SettingsDto) -> Option<DiscordChannelId> {
    [&settings.host_channel_id, &settings.announcement_channel_id]
        .into_iter()
        .map(|channel| channel.trim())
        .find(|channel| !channel.is_empty())
        .map(DiscordChannelId::new)
}

/// The channel for host alerts: the host channel when one is mapped,
/// otherwise `fallback` (the announcement channel).
#[cfg(feature = "live")]
pub(crate) fn host_alert_channel(app: &AppHandle, fallback: Option<String>) -> Option<String> {
    crate::host::read_settings(app)
        .ok()
        .and_then(|settings| lease_channel(&settings))
        .map(|channel| channel.0)
        .or(fallback)
}

/// The port and channel for the Discord lease: the token in the keychain and
/// the lease channel. `None` when either is missing.
#[cfg(feature = "live")]
fn live_lease_port(app: &AppHandle) -> Option<(swap_discord::HttpDiscordPort, DiscordChannelId)> {
    let channel = lease_channel(&crate::host::read_settings(app).ok()?)?;
    let token = app
        .state::<crate::setup_host::BotRuntime>()
        .current_token()
        .ok()??;
    let port = swap_discord::HttpDiscordPort::new(&token).ok()?;
    Some((port, channel))
}

/// What one Discord lease heartbeat decided.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LeaseTick {
    Held,
    /// Another computer holds the lease.
    Lost,
    /// The lease write failed for [`LEASE_GRACE_SECS`].
    Stop,
}

/// Renew the Discord lease at the fence epoch and keep the lease as read.
pub(crate) async fn renew_lease(
    data: &Path,
    fence: &WriterFence,
    discord: &dyn DiscordPort,
    channel: &DiscordChannelId,
    now: i64,
    runtime: &BackupRuntime,
) -> LeaseTick {
    let Ok(me) = machine_id(data) else {
        return LeaseTick::Stop;
    };
    let token = Db::open(data.join(DB_FILE))
        .map_err(writer::WriterError::from)
        .and_then(|db| writer::read_lease_token(db.conn(), &me));
    let renewal = match token {
        Ok(Some(token)) => {
            writer_lease::renew(discord, channel, &me, &token, fence.epoch(), now).await
        }
        // The claim stored no lease id: the lease is not this machine's.
        _ => return LeaseTick::Stop,
    };
    let mut renewed_at = runtime
        .lease_renewed_at
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match renewal {
        Ok(Renewal::Held(lease)) => {
            record_lease(data, &lease);
            *renewed_at = Some(now);
            LeaseTick::Held
        }
        Ok(Renewal::Lost(lease)) => {
            record_lease(data, &lease);
            LeaseTick::Lost
        }
        Err(error) => {
            eprintln!("the bot lock in Discord was not renewed: {error}");
            if now - renewed_at.unwrap_or(now) >= LEASE_GRACE_SECS {
                LeaseTick::Stop
            } else {
                LeaseTick::Held
            }
        }
    }
}

/// Take over the bot lock after a typed confirmation, and the Discord lease
/// too when the app has a port. Returns the new epoch.
pub(crate) async fn take_over_writer(
    data: &Path,
    now: i64,
    confirmation: &str,
    lease: Option<(&dyn DiscordPort, &DiscordChannelId)>,
) -> Result<u64, HostError> {
    if confirmation.trim() != writer::TAKEOVER_CONFIRMATION {
        return Err(HostError::confirmation(writer::TAKEOVER_CONFIRMATION));
    }
    let config = read_config(data);
    let root = config.root();
    let me = machine_id(data).map_err(HostError::bot_lock)?;
    let map_error = |error| map_writer_error(error, data, config.folder.as_deref());
    let Some((discord, channel)) = lease else {
        let db = Db::open(data.join(DB_FILE)).map_err(|error| map_error(error.into()))?;
        return writer::take_over(db.conn(), root.as_deref(), &me, now, confirmation)
            .map_err(map_error);
    };
    let (previous, next) = lease_tokens(data, &me).map_err(map_error)?;
    let (epoch, written) = writer_lease::acquire(
        discord,
        channel,
        &me,
        (previous.as_deref(), &next),
        now,
        |lease| {
            let db = Db::open(data.join(DB_FILE))?;
            writer::record_discord_lease(db.conn(), lease)?;
            let epoch = writer::take_over(db.conn(), root.as_deref(), &me, now, confirmation)?;
            writer::store_lease_token(db.conn(), &me, &next)?;
            Ok(epoch)
        },
    )
    .await
    .map_err(|error| match error {
        LeaseError::Writer(error) => map_error(error),
        LeaseError::Discord(error) => HostError::bot_lock(error.to_string()),
    })?;
    record_lease(data, &written);
    Ok(epoch)
}

/// The refusal code when another computer owns the event (MSW-271).
pub(crate) const CODE_FOREIGN_WRITER: &str = "MSW-WRITE-001";

/// Refuse a write when another computer owns the event, or when this copy is
/// behind the owner's. This runs again at the write itself, so a takeover
/// after the screen loaded cannot write. The refusal names the owner and,
/// when this copy is older, the newer copy (MSW-271).
pub(crate) fn admit_write(data: &Path, now: i64) -> Result<(), HostError> {
    let config = read_config(data);
    let me = machine_id(data).map_err(HostError::bot_lock)?;
    let db = Db::open(data.join(DB_FILE))
        .map_err(|error| HostError::write(redact(error, data, None)))?;
    match swap_engine::writer_guard::admit(db.conn(), config.root().as_deref(), &me, now)
        .map_err(|error| map_writer_error(error, data, config.folder.as_deref()))?
    {
        swap_engine::writer_guard::WriteAccess::Allowed => Ok(()),
        swap_engine::writer_guard::WriteAccess::Refused(refusal) => Err(foreign_writer(refusal)),
    }
}

/// The typed refusal as the host error that crosses IPC: the owner, when it
/// was last seen, and the newer copy.
pub(crate) fn foreign_writer(refusal: swap_engine::writer_guard::ForeignWriter) -> HostError {
    let message = swap_engine::writer_guard::refusal_text(&refusal);
    let detail = serde_json::json!({
        "kind": "foreignWriter",
        "ownerName": refusal.owner_name,
        "lastSeen": refusal.last_seen,
        "newerCopy": refusal.newer_copy,
    });
    HostError {
        code: CODE_FOREIGN_WRITER.to_string(),
        message,
        detail: Some(detail.to_string()),
    }
}

/// What the periodic timer did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct TickOutcome {
    pub daily: bool,
    pub lost_lock_at: Option<i64>,
    /// The heartbeat could not write: stop the bot.
    pub stop_bot: bool,
}

/// One timer tick: write the heartbeat while the bot runs (`fence` is the
/// running bot's fence), and take the daily backup when the newest daily
/// backup is 24 hours old or older.
pub(crate) fn tick(
    data: &Path,
    fence: Option<&WriterFence>,
    now: i64,
    failures: &FailureSink,
) -> Result<TickOutcome, HostError> {
    let bot_running = fence.is_some();
    let mut outcome = TickOutcome::default();
    let config = read_config(data);
    let db_path = data.join(DB_FILE);
    if !db_path.exists() {
        return Ok(outcome);
    }
    let db = Db::open(&db_path).map_err(|error| HostError::write(redact(error, data, None)))?;
    let me = machine_id(data).map_err(HostError::bot_lock)?;
    let root = config.root();
    let writer_state = match fence {
        Some(fence) => match writer::heartbeat(db.conn(), root.as_deref(), &me, fence.epoch(), now)
        {
            Ok(state) => state,
            Err(error) => {
                // Another computer may soon see this lock as stale: stop the bot.
                let error = map_writer_error(error, data, config.folder.as_deref());
                record_failure(failures, now, &error);
                outcome.stop_bot = true;
                return Ok(outcome);
            }
        },
        None => writer::check(db.conn(), root.as_deref(), &me, now)
            .map_err(|error| map_writer_error(error, data, config.folder.as_deref()))?,
    };
    if let WriterState::Foreign(_) = writer_state {
        if bot_running {
            outcome.lost_lock_at = Some(now);
        }
        // A foreign writer owns the backup folder. Do not write a daily
        // backup or run retention against its data.
        return Ok(outcome);
    }
    // Keep the folder stamp current while the bot writes: a copy on another
    // computer sees that it is behind without waiting for a host command
    // (MSW-271). Best effort: the lock is the authority.
    if let Some(root) = config.root()
        && let Ok(stamp) = writer::db_stamp(db.conn())
    {
        let _ = writer::write_folder_stamp(&root, &me, now, &stamp);
    }
    if let Some(root) = config.root() {
        let last = match backup::last_backup_at(&root, BackupKind::Daily) {
            Ok(last) => last,
            Err(error) => {
                let error = map_create_error(error, data, config.folder.as_deref());
                record_failure(failures, now, &error);
                return Err(error);
            }
        };
        if last.is_none_or(|last| now - last >= DAILY_INTERVAL_SECS) {
            match run_backup(data, &db, BackupKind::Daily, now) {
                Ok(_) => {
                    clear_failure(failures);
                    outcome.daily = true;
                }
                Err(error) => {
                    record_failure(failures, now, &error);
                    return Err(error);
                }
            }
        }
    }
    Ok(outcome)
}

/// Start the timer: one tick every heartbeat interval.
pub fn spawn_timer(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let period = std::time::Duration::from_secs(writer::HEARTBEAT_SECS as u64);
        loop {
            tokio::time::sleep(period).await;
            let Ok(data) = data_dir(&app) else {
                continue;
            };
            #[cfg(feature = "live")]
            let running = app.state::<crate::live_runtime::LiveRuntime>().is_running();
            #[cfg(not(feature = "live"))]
            let running = false;
            let fence = running
                .then(|| {
                    app.state::<BackupRuntime>()
                        .fence
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .clone()
                })
                .flatten();
            let now = crate::host::now_secs();
            let failures = app.state::<BackupRuntime>().failure_sink();
            let tick_data = data.clone();
            let tick_fence = fence.clone();
            let result = tauri::async_runtime::spawn_blocking(move || {
                tick(&tick_data, tick_fence.as_ref(), now, &failures)
            })
            .await;
            match result {
                Ok(Ok(mut outcome)) => {
                    #[cfg(feature = "live")]
                    if let Some(fence) = &fence
                        && !outcome.stop_bot
                        && outcome.lost_lock_at.is_none()
                        && let Some((discord, channel)) = live_lease_port(&app)
                    {
                        let runtime = app.state::<BackupRuntime>();
                        match renew_lease(&data, fence, &discord, &channel, now, &runtime).await {
                            LeaseTick::Held => {}
                            LeaseTick::Lost => outcome.lost_lock_at = Some(now),
                            LeaseTick::Stop => outcome.stop_bot = true,
                        }
                    }
                    #[cfg(feature = "live")]
                    if outcome.stop_bot || outcome.lost_lock_at.is_some() {
                        let live = app.state::<crate::live_runtime::LiveRuntime>();
                        if let Err(error) = live.stop().await {
                            eprintln!("the bot did not stop after it lost the bot lock: {error}");
                        }
                    }
                    if let Some(at) = outcome.lost_lock_at {
                        *app.state::<BackupRuntime>()
                            .lost_lock_at
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(at);
                    }
                }
                Ok(Err(error)) => eprintln!("backup timer: {error}"),
                Err(error) => eprintln!("backup timer task failed: {error}"),
            }
        }
    });
}

fn status(app: &AppHandle, runtime: &BackupRuntime) -> Result<BackupStatusDto, HostError> {
    let data = data_dir(app).map_err(HostError::write)?;
    let config = read_config(&data);
    let now = crate::host::now_secs();
    let mut folder_error = None;
    let backups = match config.root() {
        Some(root) => match items(&root) {
            Ok(backups) => backups,
            Err(error) => {
                folder_error = Some(map_folder_error(error, &data, config.folder.as_deref()));
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    let mut lost_lock_at = *runtime
        .lost_lock_at
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let me = machine_id(&data).map_err(HostError::bot_lock)?;
    let db = Db::open(data.join(DB_FILE))
        .map_err(|error| HostError::write(redact(error, &data, None)))?;
    let state = writer::check(db.conn(), config.root().as_deref(), &me, now)
        .map_err(|error| map_writer_error(error, &data, config.folder.as_deref()))?;
    let newer_copy = newer_copy_dto(db.conn(), config.root().as_deref());
    let writer = match state {
        WriterState::Free | WriterState::Own => {
            lost_lock_at = None;
            writer_dto(state, None, newer_copy)
        }
        WriterState::Foreign(_) => writer_dto(state, lost_lock_at, newer_copy),
    };
    *runtime
        .lost_lock_at
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = lost_lock_at;
    let last_failure = runtime
        .last_failure
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    Ok(BackupStatusDto {
        folder_name: config.folder.as_deref().map(folder_name),
        folder_error,
        last_failure,
        checked_at: now,
        keep_transition: config.keep_transition,
        keep_daily: config.keep_daily,
        backups,
        writer,
        restore_check: restore_check(db.conn())
            .map_err(|error| HostError::write(redact(error, &data, None)))?,
    })
}

async fn pick_folder(app: &AppHandle) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |folder| {
        let _ = sender.send(folder);
    });
    let Some(folder) = receiver
        .await
        .map_err(|_| "the folder dialog closed".to_string())?
    else {
        return Ok(None);
    };
    let path = folder
        .into_path()
        .map_err(|_| "the selected folder is not a local folder".to_string())?;
    Ok(Some(path))
}

/// Refuse a backup folder inside the app data folder: a backup there does not
/// survive the loss of this computer's data.
fn check_folder(data: &Path, folder: &Path) -> Result<(), HostError> {
    let canonical = folder
        .canonicalize()
        .map_err(|_| HostError::folder("The selected folder is not readable."))?;
    let data = data.canonicalize().unwrap_or_else(|_| data.to_path_buf());
    if canonical.starts_with(&data) {
        return Err(HostError::folder(
            "This folder is inside the app's own data. A backup there does not survive a disk loss. Choose another folder.",
        ));
    }
    Ok(())
}

#[tauri::command]
pub async fn host_backup_status(app: AppHandle) -> Result<BackupStatusDto, HostError> {
    crate::off_main_thread(move || {
        let runtime = app.state::<BackupRuntime>();
        status(&app, &runtime)
    })
    .await
}

#[tauri::command]
pub async fn host_backup_choose_folder(
    app: AppHandle,
    runtime: State<'_, BackupRuntime>,
) -> Result<BackupStatusDto, HostError> {
    let folder = pick_folder(&app).await.map_err(HostError::folder)?;
    if let Some(folder) = folder {
        let data = data_dir(&app).map_err(HostError::write)?;
        check_folder(&data, &folder)?;
        let mut config = read_config(&data);
        config.folder = Some(folder);
        write_config(&data, &config).map_err(HostError::folder)?;
        clear_failure(&runtime.failure_sink());
    }
    status(&app, &runtime)
}

#[tauri::command]
pub async fn host_backup_set_retention(
    app: AppHandle,
    keep_transition: usize,
    keep_daily: usize,
) -> Result<BackupStatusDto, HostError> {
    crate::off_main_thread(move || {
        let runtime = app.state::<BackupRuntime>();
        if !(1..=365).contains(&keep_transition) || !(1..=365).contains(&keep_daily) {
            return Err(HostError {
                code: CODE_FOLDER.to_string(),
                message: "Keep between 1 and 365 backups of each kind.".to_string(),
                detail: None,
            });
        }
        let data = data_dir(&app).map_err(HostError::write)?;
        let mut config = read_config(&data);
        config.keep_transition = keep_transition;
        config.keep_daily = keep_daily;
        write_config(&data, &config).map_err(HostError::write)?;
        if let Some(root) = config.root() {
            backup::prune(&root, config.retention())
                .map_err(|error| map_create_error(error, &data, config.folder.as_deref()))?;
        }
        status(&app, &runtime)
    })
    .await
}

#[tauri::command]
pub async fn host_backup_now(
    app: AppHandle,
    runtime: State<'_, BackupRuntime>,
) -> Result<BackupStatusDto, HostError> {
    let data = data_dir(&app).map_err(HostError::write)?;
    if read_config(&data).folder.is_none() {
        return Err(HostError::no_folder());
    }
    let failures = runtime.failure_sink();
    let worker = data.clone();
    let now = crate::host::now_secs();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let db = Db::open(worker.join(DB_FILE))
            .map_err(|error| HostError::write(redact(error, &worker, None)))?;
        admit_write(&worker, now)?;
        match run_backup(&worker, &db, BackupKind::Manual, now)? {
            Some(_) => {
                clear_failure(&failures);
                Ok(())
            }
            None => Err(HostError::no_folder()),
        }
    })
    .await
    .map_err(|error| HostError::write(error.to_string()))?;
    if let Err(error) = &result {
        record_failure(&runtime.failure_sink(), now, error);
    }
    result?;
    status(&app, &runtime)
}

#[tauri::command]
pub async fn host_backup_purge(
    app: AppHandle,
    confirmation: String,
) -> Result<BackupStatusDto, HostError> {
    crate::off_main_thread(move || {
        let runtime = app.state::<BackupRuntime>();
        let data = data_dir(&app).map_err(HostError::write)?;
        let config = read_config(&data);
        let root = config.root().ok_or_else(HostError::no_folder)?;
        admit_write(&data, crate::host::now_secs())?;
        let count = items(&root)
            .map_err(|error| map_folder_error(error, &data, config.folder.as_deref()))?
            .len();
        backup::purge(&root, &confirmation)
            .map_err(|error| map_purge_error(error, &data, config.folder.as_deref()))?;
        if let Ok(db) = Db::open(data.join(DB_FILE))
            && let Ok(Some(event_id)) = MetaRepo::get(db.conn(), "host.current_event")
        {
            let label = config
                .folder
                .as_deref()
                .map(folder_name)
                .unwrap_or_else(|| "the backup folder".to_string());
            let _ = AuditRepo::insert(
                db.conn(),
                &event_id,
                crate::host::now_secs(),
                "Host",
                "Every backup deleted",
                Some(&label),
                &serde_json::json!({ "backups": count }).to_string(),
            );
        }
        clear_failure(&runtime.failure_sink());
        status(&app, &runtime)
    })
    .await
}

#[tauri::command]
pub async fn host_backup_delete_incomplete(
    app: AppHandle,
    id: String,
) -> Result<BackupStatusDto, HostError> {
    crate::off_main_thread(move || {
        let runtime = app.state::<BackupRuntime>();
        let data = data_dir(&app).map_err(HostError::write)?;
        let config = read_config(&data);
        let root = config.root().ok_or_else(HostError::no_folder)?;
        admit_write(&data, crate::host::now_secs())?;
        backup::delete_incomplete(&root, &id)
            .map_err(|error| map_delete_error(error, &data, config.folder.as_deref()))?;
        if let Ok(db) = Db::open(data.join(DB_FILE))
            && let Ok(Some(event_id)) = MetaRepo::get(db.conn(), "host.current_event")
        {
            let _ = AuditRepo::insert(
                db.conn(),
                &event_id,
                crate::host::now_secs(),
                "Host",
                "Incomplete backup deleted",
                Some(&id),
                &serde_json::json!({ "backup": id }).to_string(),
            );
        }
        status(&app, &runtime)
    })
    .await
}

#[tauri::command]
pub async fn host_writer_takeover(
    app: AppHandle,
    runtime: State<'_, BackupRuntime>,
    confirmation: String,
) -> Result<BackupStatusDto, HostError> {
    let data = data_dir(&app).map_err(HostError::write)?;
    let now = crate::host::now_secs();
    #[cfg(feature = "live")]
    let port = live_lease_port(&app);
    #[cfg(feature = "live")]
    let lease = port
        .as_ref()
        .map(|(discord, channel)| (discord as &dyn DiscordPort, channel));
    #[cfg(not(feature = "live"))]
    let lease = None;
    let epoch = take_over_writer(&data, now, &confirmation, lease).await?;
    // A bot that runs on this computer keeps running at the new epoch.
    if let Some(fence) = runtime
        .fence
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
    {
        fence.set_epoch(epoch);
    }
    *runtime
        .lost_lock_at
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    status(&app, &runtime)
}

fn restore_root(data: &Path, runtime: &BackupRuntime) -> Result<(PathBuf, PathBuf), HostError> {
    let chosen = runtime
        .restore_source
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let folder = chosen
        .or_else(|| read_config(data).folder)
        .ok_or_else(HostError::no_folder)?;
    Ok((backup::backup_root(&folder), folder))
}

#[tauri::command]
pub async fn host_restore_choose_folder(
    app: AppHandle,
    runtime: State<'_, BackupRuntime>,
) -> Result<RestoreSourceDto, HostError> {
    let folder = pick_folder(&app).await.map_err(HostError::folder)?;
    if let Some(folder) = folder {
        *runtime
            .restore_source
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(folder);
    }
    host_restore_source(app).await
}

#[tauri::command]
pub async fn host_restore_source(app: AppHandle) -> Result<RestoreSourceDto, HostError> {
    crate::off_main_thread(move || {
        let runtime = app.state::<BackupRuntime>();
        let data = data_dir(&app).map_err(HostError::write)?;
        let Ok((root, folder)) = restore_root(&data, &runtime) else {
            return Ok(RestoreSourceDto {
                folder_name: None,
                backups: Vec::new(),
            });
        };
        let backups =
            items(&root).map_err(|error| map_folder_error(error, &data, Some(&folder)))?;
        Ok(RestoreSourceDto {
            folder_name: Some(folder_name(&folder)),
            backups,
        })
    })
    .await
}

fn newest_recovery_dir(data: &Path) -> Option<PathBuf> {
    let parent = data.join(PRE_RESTORE_DIR);
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(parent)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    dirs.sort_by(|left, right| right.file_name().cmp(&left.file_name()));
    dirs.into_iter().next()
}

#[tauri::command]
pub async fn host_backup_reveal_folder(app: AppHandle) -> Result<(), HostError> {
    crate::off_main_thread(move || {
        let data = data_dir(&app).map_err(HostError::write)?;
        let folder = read_config(&data).folder.ok_or_else(HostError::no_folder)?;
        app.opener()
            .reveal_item_in_dir(&folder)
            .map_err(|error| HostError::folder(redact(error, &data, Some(&folder))))
    })
    .await
}

#[tauri::command]
pub async fn host_open_recovery_folder(app: AppHandle) -> Result<(), HostError> {
    crate::off_main_thread(move || {
        let data = data_dir(&app).map_err(HostError::write)?;
        let folder = newest_recovery_dir(&data).ok_or_else(|| HostError {
            code: CODE_FOLDER.to_string(),
            message: "There is no recovery folder yet. Restore a backup first.".to_string(),
            detail: None,
        })?;
        app.opener()
            .open_path(folder.to_string_lossy().to_string(), None::<&str>)
            .map_err(|error| HostError::folder(redact(error, &data, Some(&folder))))
    })
    .await
}

fn preview(data: &Path, root: &Path, id: &str) -> Result<RestorePreviewDto, backup::BackupError> {
    let manifest = backup::verify_backup(root, id)?;
    let current = data.join(DB_FILE);
    let staleness = if current.exists() {
        let db = Db::open(&current)?;
        backup::compare_with_current(&manifest, db.conn())?
    } else {
        Staleness::NoCurrentData
    };
    let (label, loss) = match staleness {
        Staleness::NoCurrentData => ("none", backup::LossReport::default()),
        Staleness::Same => ("same", backup::LossReport::default()),
        Staleness::BackupOlder { loss } => ("older", loss),
        Staleness::BackupNewer => ("newer", backup::LossReport::default()),
        Staleness::Diverged => ("diverged", backup::LossReport::default()),
    };
    Ok(RestorePreviewDto {
        id: id.to_string(),
        kind: manifest.kind.as_str().to_string(),
        created_at: manifest.created_at,
        app_version: manifest.app_version.clone(),
        files: manifest.blobs.len(),
        events: events(&manifest),
        staleness: label.to_string(),
        loss,
    })
}

#[tauri::command]
pub async fn host_restore_preview(
    app: AppHandle,
    runtime: State<'_, BackupRuntime>,
    id: String,
) -> Result<RestorePreviewDto, HostError> {
    let data = data_dir(&app).map_err(HostError::write)?;
    let (root, folder) = restore_root(&data, &runtime)?;
    tauri::async_runtime::spawn_blocking(move || {
        preview(&data, &root, &id).map_err(|error| map_preview_error(error, &data, Some(&folder)))
    })
    .await
    .map_err(|error| HostError::write(error.to_string()))?
}

#[tauri::command]
pub async fn host_restore(
    app: AppHandle,
    runtime: State<'_, BackupRuntime>,
    id: String,
    confirmation: String,
) -> Result<RestoreDoneDto, HostError> {
    if confirmation.trim() != backup::RESTORE_CONFIRMATION {
        return Err(HostError::confirmation(backup::RESTORE_CONFIRMATION));
    }
    let data = data_dir(&app).map_err(HostError::write)?;
    let (root, folder) = restore_root(&data, &runtime)?;
    let now = crate::host::now_secs();
    admit_write(&data, now)?;
    restore_now(
        &app,
        &runtime,
        &data,
        &root,
        &folder,
        &id,
        &confirmation,
        now,
    )
    .await
}

/// Reload the owner's copy when this computer is the older one (MSW-271).
///
/// The folder stamp names the copy that is ahead. The newest backup that
/// reaches it is the safe source: the restore keeps this database in
/// `pre-restore`, so the host loses nothing. The bot stays off; this computer
/// is still read-only until it takes over.
#[tauri::command]
pub async fn host_reload_from_owner(
    app: AppHandle,
    runtime: State<'_, BackupRuntime>,
) -> Result<RestoreDoneDto, HostError> {
    let data = data_dir(&app).map_err(HostError::write)?;
    let (root, folder) = restore_root(&data, &runtime)?;
    let now = crate::host::now_secs();
    let id = {
        let db = Db::open(data.join(DB_FILE))
            .map_err(|error| HostError::write(redact(error, &data, None)))?;
        let copy = writer::newer_copy(db.conn(), &root)
            .map_err(|error| map_writer_error(error, &data, Some(&folder)))?
            .ok_or_else(|| HostError {
                code: CODE_FOREIGN_WRITER.to_string(),
                message: "This computer has the newest copy. There is nothing to reload."
                    .to_string(),
                detail: None,
            })?;
        reload_source(&root, copy.audit_last_id).ok_or_else(|| HostError {
            code: CODE_FOREIGN_WRITER.to_string(),
            message: "No backup reaches the other computer's copy. Wait for that computer to make one, or take over on this computer.".to_string(),
            detail: None,
        })?
    };
    restore_now(
        &app,
        &runtime,
        &data,
        &root,
        &folder,
        &id,
        backup::RESTORE_CONFIRMATION,
        now,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn restore_now(
    app: &AppHandle,
    runtime: &BackupRuntime,
    data: &Path,
    root: &Path,
    folder: &Path,
    id: &str,
    confirmation: &str,
    now: i64,
) -> Result<RestoreDoneDto, HostError> {
    // The restore replaces the database file: stop the only long-lived
    // connection first. The token stays in the keychain, and the bot starts
    // again only after the host reconnects and the bot lock passes.
    #[cfg(feature = "live")]
    app.state::<crate::live_runtime::LiveRuntime>()
        .stop()
        .await
        .map_err(|error| HostError::restore(error.to_string()))?;
    let (root, folder, data, id) = (
        root.to_path_buf(),
        folder.to_path_buf(),
        data.to_path_buf(),
        id.to_string(),
    );
    let confirmation = confirmation.to_string();
    let report = tauri::async_runtime::spawn_blocking(move || {
        backup::restore_backup(
            &root,
            &id,
            &confirmation,
            &data,
            DB_FILE,
            &data.join(BLOB_DIR),
            now,
        )
        .map_err(|error| map_restore_error(error, &data, Some(&folder)))
    })
    .await
    .map_err(|error| HostError::restore(error.to_string()))??;
    let check_pending = Db::open(data_dir(app).map_err(HostError::write)?.join(DB_FILE))
        .ok()
        .and_then(|db| restore_recovery::is_pending(db.conn()).ok())
        .unwrap_or(true);
    *runtime
        .lost_lock_at
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    Ok(RestoreDoneDto {
        events: events(&report.manifest),
        kept_previous: report.pre_restore_dir.is_some(),
        check_pending,
    })
}

/// "Send to the others" (D-090): the bot sends again to every participant
/// it has read. The unread people stay paused until a read succeeds or the
/// host removes them. The audit log records the choice.
#[tauri::command]
pub async fn host_restore_send_to_others(app: AppHandle) -> Result<BackupStatusDto, HostError> {
    crate::off_main_thread(move || {
        let runtime = app.state::<BackupRuntime>();
        let data = data_dir(&app).map_err(HostError::write)?;
        let now = crate::host::now_secs();
        admit_write(&data, now)?;
        send_to_others(&data, now)?;
        status(&app, &runtime)
    })
    .await
}

/// Pick the version that stays current for one track whose rebuilt chain
/// differs from the backup (MSW-272). `choice` is `rebuilt` or `backup`.
#[tauri::command]
pub async fn host_restore_choose_version(
    app: AppHandle,
    track_code: String,
    choice: String,
) -> Result<BackupStatusDto, HostError> {
    crate::off_main_thread(move || {
        let runtime = app.state::<BackupRuntime>();
        let data = data_dir(&app).map_err(HostError::write)?;
        let now = crate::host::now_secs();
        admit_write(&data, now)?;
        let db = Db::open(data.join(DB_FILE))
            .map_err(|error| HostError::write(redact(error, &data, None)))?;
        swap_engine::restore_recovery::choose_version(&db, &track_code, &choice, now).map_err(
            |error| match error {
                swap_engine::EngineError::NoRestoreCheck => HostError {
                    code: CODE_RESTORE_CHECK.to_string(),
                    message: "No restore check is waiting. The bot already sends.".to_string(),
                    detail: None,
                },
                swap_engine::EngineError::NoTrackReconciliation(_) => HostError {
                    code: CODE_RESTORE_CHECK.to_string(),
                    message: "This track is no longer in the restore check. Choose Check again."
                        .to_string(),
                    detail: None,
                },
                swap_engine::EngineError::ChooseVersion => HostError {
                    code: CODE_RESTORE_CHECK.to_string(),
                    message: "Choose the rebuilt version or the backup version.".to_string(),
                    detail: None,
                },
                other => HostError::write(redact(other, &data, None)),
            },
        )?;
        status(&app, &runtime)
    })
    .await
}

fn send_to_others(data: &Path, now: i64) -> Result<(), HostError> {
    let db = Db::open(data.join(DB_FILE))
        .map_err(|error| HostError::write(redact(error, data, None)))?;
    swap_engine::restore_recovery::send_to_others(&db, now).map_err(|error| match error {
        swap_engine::EngineError::NoRestoreCheck => HostError {
            code: CODE_RESTORE_CHECK.to_string(),
            message: "No restore check is waiting. The bot already sends.".to_string(),
            detail: None,
        },
        other => HostError::write(redact(other, data, None)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use swap_core::EventState;
    use swap_db::{EventRecord, EventRepo};

    const T0: i64 = 1_800_000_000;
    // Split so that the canary is not a secret-shaped literal in the source.
    const TOKEN: &str = concat!(
        "MTIzNDU2",
        "Nzg5MDEy",
        "MzQ1Njc4",
        ".GhIjKl.",
        "planted-token-canary-0123456789",
    );

    fn write_snapshot(root: &Path, id: &str, created_at: i64, audit_last_id: i64) {
        let dir = root.join("snapshots").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = serde_json::json!({
            "format_version": backup::FORMAT_VERSION,
            "app_version": "0.2.0",
            "kind": "daily",
            "created_at": created_at,
            "created_at_utc": "2026-12-01T00:00:00Z",
            "schema_version": 1,
            "events": [],
            "db_sha256": "00",
            "db_size": 0,
            "blobs": [],
            "ledger": {
                "audit_last_id": audit_last_id,
                "audit_last_hash": "abcd",
                "seen_pairs": 0,
                "deliveries": 0,
                "outbox_last_hash": null
            }
        });
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn the_reload_source_is_the_newest_backup_that_reaches_the_owner() {
        let dir = tempfile::tempdir().unwrap();
        let root = backup::backup_root(&dir.path().join("usb"));
        assert_eq!(reload_source(&root, 5), None);
        write_snapshot(&root, "20261101T000000Z-daily", T0, 4);
        write_snapshot(&root, "20261102T000000Z-daily", T0 + 60, 6);
        assert_eq!(
            reload_source(&root, 5).as_deref(),
            Some("20261102T000000Z-daily")
        );
        assert_eq!(reload_source(&root, 7), None);
    }

    #[test]
    fn the_writer_dto_keeps_the_lock_state_and_heartbeat() {
        let lock = writer::WriterLock {
            machine_id: "other-machine".to_string(),
            heartbeat_at: T0,
            epoch: 3,
        };
        let foreign = writer_dto(WriterState::Foreign(lock), Some(T0 - 60), None);
        let json = serde_json::to_value(foreign).unwrap();
        assert_eq!(json["state"], "foreign");
        assert_eq!(json["heartbeatAt"], T0);
        assert_eq!(json["lostLockAt"], T0 - 60);
        assert_eq!(json["ownerName"], "other-ma");
        assert_eq!(json["newerCopy"], serde_json::Value::Null);

        for (state, expected) in [(WriterState::Free, "free"), (WriterState::Own, "own")] {
            let json = serde_json::to_value(writer_dto(state, Some(T0), None)).unwrap();
            assert_eq!(json["state"], expected);
            assert_eq!(json["lostLockAt"], serde_json::Value::Null);
        }
    }

    fn data_with_event(dir: &Path) -> PathBuf {
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let db = Db::open(data.join(DB_FILE)).unwrap();
        EventRepo::insert(
            db.conn(),
            &EventRecord {
                id: "evt-1".to_string(),
                name: "Night Shift Swap".to_string(),
                state: EventState::Signup,
                seed: 1,
                settings_json: "{}".to_string(),
                created_at: T0,
                updated_at: T0,
            },
        )
        .unwrap();
        data
    }

    fn select_folder(data: &Path, folder: &Path) {
        std::fs::create_dir_all(folder).unwrap();
        write_config(
            data,
            &BackupConfig {
                folder: Some(folder.to_path_buf()),
                ..BackupConfig::default()
            },
        )
        .unwrap();
    }

    fn failure_sink() -> FailureSink {
        Arc::new(Mutex::new(None))
    }

    fn files_under(path: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(path).unwrap().flatten() {
            if entry.path().is_dir() {
                out.extend(files_under(&entry.path()));
            } else {
                out.push(entry.path());
            }
        }
        out
    }

    #[test]
    fn no_folder_means_no_hook_and_no_backup() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        assert!(transition_hook(&data, failure_sink()).is_none());
        let db = Db::open(data.join(DB_FILE)).unwrap();
        assert!(
            run_backup(&data, &db, BackupKind::Manual, T0)
                .unwrap()
                .is_none()
        );
    }

    // scenario: The app makes a daily backup
    #[test]
    fn the_daily_tick_backs_up_once_per_24_hours() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        select_folder(&data, &dir.path().join("usb"));
        assert!(tick(&data, None, T0, &failure_sink()).unwrap().daily);
        assert!(
            !tick(&data, None, T0 + DAILY_INTERVAL_SECS - 1, &failure_sink(),)
                .unwrap()
                .daily
        );
        assert!(
            tick(&data, None, T0 + DAILY_INTERVAL_SECS, &failure_sink(),)
                .unwrap()
                .daily
        );
    }

    // scenario: A computer that lost the bot lock stops the bot
    #[test]
    fn the_tick_reports_a_lost_lock_and_does_not_overwrite_it() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let usb = dir.path().join("usb");
        select_folder(&data, &usb);
        let fence = claim_writer(&data, T0).unwrap();
        // Another machine takes over through the shared backup folder.
        let other = tempfile::tempdir().unwrap();
        let other_db = Db::open(other.path().join("other.db")).unwrap();
        writer::take_over(
            other_db.conn(),
            Some(&backup::backup_root(&usb)),
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            T0 + 30,
            writer::TAKEOVER_CONFIRMATION,
        )
        .unwrap();
        let outcome = tick(&data, Some(&fence), T0 + 60, &failure_sink()).unwrap();
        assert_eq!(outcome.lost_lock_at, Some(T0 + 60));
        assert!(
            !outcome.daily,
            "a foreign writer must stop the daily backup"
        );
        assert!(
            backup::last_backup_at(&backup::backup_root(&usb), BackupKind::Daily)
                .unwrap()
                .is_none()
        );
        let error = claim_writer(&data, T0 + 61).unwrap_err();
        assert!(error.contains("Take over"));
        // After the stale window the guard lets this machine start again.
        claim_writer(&data, T0 + 30 + writer::STALE_AFTER_SECS).unwrap();
    }

    #[test]
    fn a_takeover_refuses_a_late_manual_write() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let usb = dir.path().join("usb");
        select_folder(&data, &usb);
        claim_writer(&data, T0).unwrap();
        assert!(admit_write(&data, T0 + 1).is_ok());

        let other = tempfile::tempdir().unwrap();
        let other_db = Db::open(other.path().join("other.db")).unwrap();
        writer::take_over(
            other_db.conn(),
            Some(&backup::backup_root(&usb)),
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            T0 + 30,
            writer::TAKEOVER_CONFIRMATION,
        )
        .unwrap();
        let error = admit_write(&data, T0 + 31).unwrap_err();
        assert_eq!(error.code, CODE_FOREIGN_WRITER);
        assert!(error.message.contains("Another computer owns this event"));
        let detail: serde_json::Value =
            serde_json::from_str(error.detail.as_deref().unwrap()).unwrap();
        assert_eq!(detail["kind"], "foreignWriter");
        assert_eq!(detail["ownerName"], "bbbbbbbb");
    }

    #[test]
    fn a_behind_copy_is_refused_names_the_newer_copy_and_still_reads() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let usb = dir.path().join("usb");
        select_folder(&data, &usb);
        claim_writer(&data, T0).unwrap();
        let root = backup::backup_root(&usb);
        let other = tempfile::tempdir().unwrap();
        let other_db = Db::open(other.path().join("other.db")).unwrap();
        writer::take_over(
            other_db.conn(),
            Some(&root),
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            T0 + 20,
            writer::TAKEOVER_CONFIRMATION,
        )
        .unwrap();
        // The owner's copy reached audit entry 5; this copy has none.
        writer::write_folder_stamp(
            &root,
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            T0 + 25,
            &writer::Stamp {
                audit_last_id: 5,
                audit_last_hash: Some("0f".repeat(32)),
            },
        )
        .unwrap();
        // The settings, round, plan, people, and restore commands all open
        // through this one gate.
        let error = admit_write(&data, T0 + 30).unwrap_err();
        assert_eq!(error.code, CODE_FOREIGN_WRITER);
        let detail: serde_json::Value =
            serde_json::from_str(error.detail.as_deref().unwrap()).unwrap();
        assert_eq!(detail["newerCopy"]["ownerName"], "bbbbbbbb");
        assert_eq!(detail["newerCopy"]["sequence"], 5);
        // Reads keep working on the older copy.
        let db = Db::open(data.join(DB_FILE)).unwrap();
        let events: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(events, 1);
    }

    fn select_file_as_folder(data: &Path, folder: &Path) {
        std::fs::write(folder, b"not a folder").unwrap();
        write_config(
            data,
            &BackupConfig {
                folder: Some(folder.to_path_buf()),
                ..BackupConfig::default()
            },
        )
        .unwrap();
    }

    // scenario: A failed backup stops the transition
    #[test]
    fn a_failed_transition_backup_is_kept_for_the_card() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let sink = failure_sink();
        select_file_as_folder(&data, &dir.path().join("usb"));
        let hook = transition_hook(&data, sink.clone()).unwrap();
        let db = Db::open(data.join(DB_FILE)).unwrap();
        let error = hook(&db, "evt-1").unwrap_err();
        assert!(error.starts_with("MSW-BACKUP-003"), "{error}");
        let failure = sink
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
            .expect("a failure is recorded");
        assert_eq!(failure.code, CODE_WRITE);
        assert!(failure.message.contains("did not change your event data"));
        assert!(failure.message.contains("folder is writable"));

        // A later successful transition clears the failure.
        let usb = dir.path().join("usb");
        std::fs::remove_file(&usb).unwrap();
        select_folder(&data, &usb);
        hook(&db, "evt-1").unwrap();
        assert!(
            sink.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_none()
        );
    }

    #[test]
    fn a_failed_daily_backup_is_kept_for_the_card() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let sink = failure_sink();
        select_file_as_folder(&data, &dir.path().join("usb"));
        let error = tick(&data, None, T0, &sink).unwrap_err();
        assert_eq!(error.code, CODE_WRITE);
        assert_eq!(
            sink.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .as_ref()
                .map(|failure| failure.code.as_str()),
            Some(CODE_WRITE)
        );
    }

    // scenario: The host chooses a backup folder
    #[test]
    fn a_folder_inside_the_app_data_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let inside = data.join("backups");
        std::fs::create_dir_all(&inside).unwrap();
        assert!(check_folder(&data, &inside).is_err());
        let outside = dir.path().join("usb");
        std::fs::create_dir_all(&outside).unwrap();
        check_folder(&data, &outside).unwrap();
    }

    #[test]
    fn command_errors_use_stable_codes_and_host_copy() {
        let data = Path::new("/home/host/data");
        let folder = Path::new("/media/usb");
        let confirmation = map_preview_error(
            backup::BackupError::Confirmation("RESTORE"),
            data,
            Some(folder),
        );
        assert_eq!(confirmation.code, CODE_CONFIRM);
        assert!(confirmation.message.contains("capital letters"));
        assert!(!confirmation.message.contains('/'));

        let damaged = map_preview_error(
            backup::BackupError::BlobMismatch("S7F3A.it".to_string()),
            data,
            Some(folder),
        );
        assert_eq!(damaged.code, CODE_DAMAGED);
        assert!(damaged.message.contains("One file is damaged"));
        assert!(!damaged.detail.unwrap_or_default().contains("S7F3A.it"));

        let write = map_create_error(
            backup::BackupError::Io(std::io::Error::other("The folder is not writable.")),
            data,
            Some(folder),
        );
        assert_eq!(write.code, CODE_WRITE);
        assert!(write.message.contains("did not change your event data"));
        assert!(write.message.contains("folder is writable"));
        assert!(!write.detail.unwrap_or_default().contains("/home/host"));

        let full = map_create_error(
            backup::BackupError::Io(std::io::Error::from_raw_os_error(28)),
            data,
            Some(folder),
        );
        assert_eq!(full.code, CODE_WRITE);
        assert!(full.message.contains("backup drive is full"));
        assert!(full.message.contains("Free disk space"));
        assert!(!full.message.contains("folder is writable"));

        let read_only = map_create_error(
            backup::BackupError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "The folder is read-only.",
            )),
            data,
            Some(folder),
        );
        assert_eq!(read_only.code, CODE_WRITE);
        assert!(read_only.message.contains("folder is writable"));

        let app_data = HostError::write("the app's own data is not writable");
        assert!(app_data.message.contains("folder is writable"));
        assert!(app_data.message.contains("free space"));

        let newer = map_preview_error(
            backup::BackupError::SchemaTooNew {
                found: 2,
                supported: 1,
            },
            data,
            Some(folder),
        );
        assert_eq!(newer.code, CODE_NEWER_APP);
        assert!(newer.message.contains("newer app version"));
        assert!(!newer.message.contains("damaged"));

        let restore_full = map_restore_error(
            backup::BackupError::Io(std::io::Error::from_raw_os_error(28)),
            data,
            Some(folder),
        );
        assert_eq!(restore_full.code, CODE_WRITE);
        assert!(restore_full.message.contains("app data drive is full"));
        assert!(restore_full.message.contains("bot is off"));

        let applied = map_restore_error(
            backup::BackupError::AppliedAudit(swap_db::DbError::InvalidEnum("x".to_string())),
            data,
            Some(folder),
        );
        assert_eq!(applied.code, CODE_RESTORE_AUDIT);
        assert!(
            applied
                .message
                .contains("event data now matches the backup")
        );
        assert!(applied.message.contains("Choose Reconnect bot"));

        let json = serde_json::to_value(HostError::damaged("detail")).unwrap();
        assert_eq!(json["code"], CODE_DAMAGED);
        assert!(json["message"].as_str().unwrap().contains("One file"));
        assert_eq!(
            json["detail"],
            "The backup has a file or record that the app cannot read."
        );
    }

    #[test]
    fn errors_do_not_show_absolute_paths() {
        let data = Path::new("/home/host/.local/share/monsquaz");
        let folder = Path::new("/media/usb");
        let message = redact(
            "unable to open database file: /home/host/.local/share/monsquaz/monsquaz.db and /media/usb/x",
            data,
            Some(folder),
        );
        assert!(!message.contains("/home/host"));
        assert!(!message.contains("/media/usb"));
        assert!(message.contains("the app's own data"));
    }

    #[test]
    fn the_newest_recovery_folder_is_opened() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let earlier = data.join(PRE_RESTORE_DIR).join("100");
        let later = data.join(PRE_RESTORE_DIR).join("200");
        std::fs::create_dir_all(&earlier).unwrap();
        std::fs::create_dir_all(&later).unwrap();
        assert_eq!(newest_recovery_dir(&data), Some(later));
    }

    // scenario: A backup never contains the bot token
    #[test]
    fn a_backup_never_contains_the_planted_bot_token() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let usb = dir.path().join("usb");
        select_folder(&data, &usb);
        // Plant the token everywhere near the data that is not the keychain:
        // the settings file, a log file, and the process environment.
        std::fs::write(
            data.join("host-settings.json"),
            format!("{{\"botIdentity\":\"{TOKEN}\"}}"),
        )
        .unwrap();
        std::fs::write(data.join("app.log"), format!("Authorization: Bot {TOKEN}")).unwrap();
        let session = crate::setup_host::SessionTokenStore::default();
        crate::setup_host::TokenStore::set(&session, TOKEN).unwrap();

        let db = Db::open(data.join(DB_FILE)).unwrap();
        run_backup(&data, &db, BackupKind::Manual, T0)
            .unwrap()
            .unwrap();
        let fence = claim_writer(&data, T0).unwrap();
        assert!(
            tick(
                &data,
                Some(&fence),
                T0 + DAILY_INTERVAL_SECS,
                &failure_sink()
            )
            .unwrap()
            .daily
        );

        let files = files_under(&usb);
        assert!(files.len() >= 4, "{files:?}");
        for path in files {
            let bytes = std::fs::read(&path).unwrap();
            assert!(
                !bytes
                    .windows(TOKEN.len())
                    .any(|window| window == TOKEN.as_bytes()),
                "{} holds the bot token",
                path.display()
            );
        }
    }

    // scenario: A second app on the same computer cannot run the bot
    #[test]
    fn start_refuses_while_the_db_lock_file_is_held() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let other_process = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data.join(DB_LOCK_FILE))
            .unwrap();
        other_process.lock().unwrap();
        let error = hold_db_lock(&data).unwrap_err();
        assert!(error.starts_with(CODE_BOT_LOCK), "{error}");
        assert!(error.contains("Another Monsquaz Swap app on this computer"));
        assert!(!error.contains(&data.display().to_string()));
        other_process.unlock().unwrap();
        hold_db_lock(&data).unwrap();
        // The process keeps the lock: a second claim in the same process passes.
        hold_db_lock(&data).unwrap();
        let probe = std::fs::File::open(data.join(DB_LOCK_FILE)).unwrap();
        assert!(matches!(
            probe.try_lock_shared(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
    }

    // scenario: A failed bot lock check in the backup folder stops the bot
    #[test]
    fn a_failed_heartbeat_stops_the_bot() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let usb = dir.path().join("usb");
        select_folder(&data, &usb);
        let fence = claim_writer(&data, T0).unwrap();
        // The folder copy turns into a symbolic link: the heartbeat cannot write.
        let lock = backup::backup_root(&usb).join(writer::LOCK_FILE);
        std::fs::remove_file(&lock).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("elsewhere"), &lock).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(dir.path().join("elsewhere"), &lock).unwrap();
        let sink = failure_sink();
        let outcome = tick(&data, Some(&fence), T0 + 60, &sink).unwrap();
        assert!(outcome.stop_bot);
        assert_eq!(outcome.lost_lock_at, None);
        assert_eq!(sink.lock().unwrap().as_ref().unwrap().code, CODE_BOT_LOCK);
        // A tick without a running bot does not ask for a stop.
        assert!(!tick(&data, None, T0 + 120, &sink).is_ok_and(|outcome| outcome.stop_bot));
    }

    // scenario: A recent bot lock in Discord blocks the bot without a shared backup folder
    #[tokio::test]
    async fn a_fresh_discord_lease_refuses_the_start_and_shows_the_foreign_lock() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let discord = swap_discord::FakeDiscord::new();
        let channel = DiscordChannelId::new("alerts");
        discord
            .send_channel_message(
                &channel,
                writer_lease::render("0123456789abcdef", 4, T0 - 10),
            )
            .await
            .unwrap();
        let error = claim_writer_with_lease(&data, T0, &discord, &channel)
            .await
            .unwrap_err();
        assert_eq!(error, foreign_message());
        // The status card reads the same foreign lock without a new request.
        let db = Db::open(data.join(DB_FILE)).unwrap();
        let me = machine_id(&data).unwrap();
        assert!(matches!(
            writer::check(db.conn(), None, &me, T0 + 1).unwrap(),
            WriterState::Foreign(_)
        ));
    }

    // scenario: The host takes over the bot lock
    #[tokio::test]
    async fn the_takeover_takes_the_discord_lease() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let discord = swap_discord::FakeDiscord::new();
        let channel = DiscordChannelId::new("alerts");
        discord
            .send_channel_message(
                &channel,
                writer_lease::render("0123456789abcdef", 4, T0 - 10),
            )
            .await
            .unwrap();
        let error = take_over_writer(&data, T0, "take over", Some((&discord, &channel)))
            .await
            .unwrap_err();
        assert_eq!(error.code, CODE_CONFIRM);
        let epoch = take_over_writer(
            &data,
            T0,
            writer::TAKEOVER_CONFIRMATION,
            Some((&discord, &channel)),
        )
        .await
        .unwrap();
        assert_eq!(epoch, 5);
        let me = machine_id(&data).unwrap();
        let token = writer::read_lease_token(Db::open(data.join(DB_FILE)).unwrap().conn(), &me)
            .unwrap()
            .unwrap();
        let lease = writer_lease::read(&discord, &channel, &me, &[&token])
            .await
            .unwrap()
            .unwrap();
        assert_eq!(lease.lock.machine_id, me);
        assert_eq!(lease.lock.epoch, 5);
        // The bot can start after the takeover, with a newer epoch.
        let fence = claim_writer_with_lease(&data, T0 + 1, &discord, &channel)
            .await
            .unwrap();
        assert_eq!(fence.epoch(), 6);
    }

    // scenario: A failed bot lock check in Discord stops the bot after 3 minutes
    #[tokio::test]
    async fn a_failing_discord_lease_stops_the_bot_only_after_the_grace_time() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let discord = swap_discord::FakeDiscord::new();
        let channel = DiscordChannelId::new("alerts");
        let fence = claim_writer_with_lease(&data, T0, &discord, &channel)
            .await
            .unwrap();
        let runtime = BackupRuntime::new();
        assert_eq!(
            renew_lease(&data, &fence, &discord, &channel, T0 + 60, &runtime).await,
            LeaseTick::Held
        );
        assert_eq!(LEASE_GRACE_SECS, 180, "3 minutes");
        for at in [T0 + 120, T0 + 60 + LEASE_GRACE_SECS - 1] {
            discord.fail_next_fetch(swap_discord::DiscordError::RateLimited);
            assert_eq!(
                renew_lease(&data, &fence, &discord, &channel, at, &runtime).await,
                LeaseTick::Held,
                "a failed write inside 3 minutes keeps the bot running"
            );
        }
        discord.fail_next_fetch(swap_discord::DiscordError::RateLimited);
        assert_eq!(
            renew_lease(
                &data,
                &fence,
                &discord,
                &channel,
                T0 + 60 + LEASE_GRACE_SECS,
                &runtime
            )
            .await,
            LeaseTick::Stop
        );
        // Another computer takes the lease: the next renewal reports the loss.
        let other = tempfile::tempdir().unwrap();
        take_over_writer(
            &data_with_event(other.path()),
            T0 + 400,
            writer::TAKEOVER_CONFIRMATION,
            Some((&discord, &channel)),
        )
        .await
        .unwrap();
        assert_eq!(
            renew_lease(&data, &fence, &discord, &channel, T0 + 460, &runtime).await,
            LeaseTick::Lost
        );
        let db = Db::open(data.join(DB_FILE)).unwrap();
        assert!(!fence.still_writer(db.conn()));
    }

    // scenario: The host sends to the others during a restore check
    #[test]
    fn the_restore_check_shows_its_state_and_send_to_the_others_is_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let data = data_with_event(dir.path());
        let db = Db::open(data.join(DB_FILE)).unwrap();
        assert!(restore_check(db.conn()).unwrap().is_none());
        restore_recovery::set(
            db.conn(),
            &restore_recovery::PendingRecovery {
                events: vec!["evt-1".to_string()],
                backup_at: T0,
                restored_at: T0 + 10,
                blocked: Some(restore_recovery::RecoveryBlock {
                    reason: "no_access".to_string(),
                    participants: 1,
                    at: T0 + 20,
                }),
                unread: Some(vec!["u-1".to_string()]),
                ..Default::default()
            },
        )
        .unwrap();
        let check = restore_check(db.conn()).unwrap().unwrap();
        assert_eq!(check.state, "blocked");
        assert_eq!(check.blocked_reason.as_deref(), Some("no_access"));
        assert_eq!(check.unread_participants, 1);

        send_to_others(&data, T0 + 40).unwrap();
        let check = restore_check(db.conn()).unwrap().unwrap();
        assert_eq!(check.state, "others");
        let actions: Vec<String> = AuditRepo::list_for_event(db.conn(), "evt-1")
            .unwrap()
            .into_iter()
            .map(|row| row.action)
            .collect();
        assert!(actions.contains(&"Restore check: send to the others".to_string()));
    }

    // scenario: The bot lock message goes to the host channel
    #[test]
    fn the_lease_uses_the_host_channel_when_one_is_mapped() {
        let mut settings = crate::host::SettingsDto::default();
        assert_eq!(lease_channel(&settings), None);
        settings.announcement_channel_id = "announce".to_string();
        assert_eq!(
            lease_channel(&settings),
            Some(DiscordChannelId::new("announce"))
        );
        settings.host_channel_id = " alerts ".to_string();
        assert_eq!(
            lease_channel(&settings),
            Some(DiscordChannelId::new("alerts"))
        );
    }
}
