use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, State};

use swap_core::{AssignmentStatus, EventState, Membership, Role, RoundKind, RoundStatus};
use swap_db::delete::{EventDeleteError, delete_event};
use swap_db::{
    AssignmentRepo, AuditRecord, AuditRepo, AvailabilityRepo, Db, DeadlineRepo, EventRecord,
    EventRepo, ExpiryStateRepo, FallbackThreadRepo, FileRepo, LateSeedRepo, LinkRepo, MetaRepo,
    PackRepo, ParticipantRepo, PlanRepo, RestoreRepo, RoundRepo, SeenRepo, TrackRepo,
};
use swap_engine::{
    CreditEntry, EngineError, EventSettings, FillInFlow, LeaveActor, Mode, RemoveReason,
    SettingsLock, TrackCredits, accept_late_seed, add_availability, add_track_comment,
    assign_fill_in, cancel_restore, claim, create_event_in, decide_expiry, dispatch_queue_wave,
    edit_plan_assignment, editable_fields, extend_seed_deadline, fill_in_available,
    fill_in_candidates, fill_in_review, generate_schedule, handover_sheet, late_seed_feasibility,
    leave_event, link_accounts, lock_roster, move_round_deadline, next_queue_release, open_round,
    open_seed_round, pass_fill_in_unchanged, pause_event, paused_since, pending_late_seeds,
    plan_edit_candidates, queue_coverage, queue_release_wall_times, redact_track_comment,
    reject_late_seed, remove_availability, remove_event, reopen_seed_round, repair_group_schedule,
    request_extension, request_restore, resume_event, reveal_delivering, reveal_package,
    reveal_zip, set_track_title, skip_for_participant, start_event_accepting_gaps,
    start_event_with_channel, start_queue_event, unlink_accounts, unresolved_turns,
    unresolved_turns_for_rounds, update_event_settings, upload_pack,
};

#[cfg(feature = "e2e")]
pub mod e2e_api;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionControlDto {
    first_run: bool,
    event: Option<EventSummaryDto>,
    bot: BotHealthDto,
    /// Which computer runs the bot, so the shell pill is right before Settings
    /// opens.
    writer: Option<crate::backup_host::WriterDto>,
    next_action: Option<NextActionDto>,
    decisions: Vec<DecisionDto>,
    activity: Vec<ActivityDto>,
    timeline: Vec<TimelineStepDto>,
    facts: Vec<EventFactDto>,
    join: JoinInfoDto,
    late_seeds: Vec<LateSeedDto>,
    queue_overview: Option<QueueOverviewDto>,
    rounds: Vec<RoundRowDto>,
    audio: crate::audio::AudioStatusDto,
    /// Slots the host passed unchanged. The queue hides their gap cards, so a
    /// pass never reopens the same card (MSW-243).
    passed_turns: Vec<PassedTurnDto>,
    /// The current round's turns with no resolution yet (MSW-253). A gap card
    /// appears only for these, so a skipped turn never asks again.
    unresolved: Vec<UnresolvedTurnDto>,
    /// The starter pack review marks (MSW-124). Host-only: no participant
    /// surface reads them.
    seed_reviews: Vec<SeedReviewDto>,
    /// The holes that no assignment row carries (MSW-259). A person who left
    /// leaves a gap with no row, so the card needs the round and the person.
    holes: Vec<HoleDto>,
    /// D-113: each track code with its seed owner's display name. The host UI
    /// names a track "Mira's seed" and never shows the code. Host-only.
    track_owners: std::collections::BTreeMap<String, String>,
}

/// D-113: a participant message names the turn, never the code: "your Round 3
/// track" in rounds mode, "your track" in queue mode. `round` is the zero-based
/// exchange index of the assignment.
fn your_track(db: &Db, event_id: &str, round: u32) -> String {
    let queue = EventRepo::get(db.conn(), event_id)
        .ok()
        .flatten()
        .and_then(|event| serde_json::from_str::<EventSettings>(&event.settings_json).ok())
        .is_some_and(|settings| settings.mode == Mode::Queue);
    if queue {
        "your track".to_string()
    } else {
        format!("your Round {} track", round + 2)
    }
}

/// D-113: each track code with its seed owner's display name.
fn track_owners(db: &Db, event_id: &str) -> std::collections::BTreeMap<String, String> {
    let names: std::collections::HashMap<String, String> =
        ParticipantRepo::list_for_event(db.conn(), event_id)
            .unwrap_or_default()
            .into_iter()
            .map(|participant| (participant.user_id, participant.display_name))
            .collect();
    TrackRepo::list_for_event(db.conn(), event_id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|track| {
            names
                .get(&track.owner_id)
                .map(|owner| (track.code, owner.clone()))
        })
        .collect()
}

/// D-113: the host label for a track, "Mira's seed". The code stays out of
/// host copy; an unknown owner reads "a track".
fn seed_label(owners: &std::collections::BTreeMap<String, String>, code: &str) -> String {
    owners
        .get(code)
        .map(|owner| format!("{owner}'s seed"))
        .unwrap_or_else(|| "a track".to_string())
}

/// The label at the start of a sentence.
fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// One open starter pack review mark (MSW-124).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedReviewDto {
    track_code: String,
    display_name: String,
    /// One sentence per difference from the pack.
    reasons: Vec<String>,
    /// One line that tells the host what to do.
    fix: String,
    flagged_at: i64,
}

/// One hole in the open round that has no assignment row (MSW-259).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HoleDto {
    round_no: u32,
    track_code: String,
    participant_id: String,
    display_name: String,
    /// Why the plan cell became a hole, in words.
    reason: String,
}

/// One turn in the open round that still needs a resolution.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnresolvedTurnDto {
    track_code: String,
    round_no: u32,
    /// No person can take the track, so the pass is the only resolution.
    pass_only: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PassedTurnDto {
    round: u32,
    track_code: String,
}

/// One round as a pattern row: one cell per track. R1 is the seed round.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundRowDto {
    round: u32,
    kind: String,
    state: String,
    deadline_at: Option<i64>,
    /// One status per track: submitted, working, offered, gap, or planned.
    cells: Vec<String>,
    /// The track code for each cell, in the same order. Host only.
    track_codes: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueOverviewDto {
    expected_songs: Option<u32>,
    tracks: usize,
    people: usize,
    exposed_pairs: usize,
    possible_pairs: usize,
    offered_pairs: usize,
    claimed_handoffs: usize,
    target_handoffs: usize,
    /// Claims a person can still take. Both queue lines read it (MSW-285).
    waiting_claims: usize,
    paused: usize,
    gap_count: usize,
    gap_reasons: Vec<GapReasonDto>,
    gaps: Vec<QueueGapDto>,
    next_wave: u32,
    next_release_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueGapDto {
    track_code: String,
    participant_id: String,
    reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GapReasonDto {
    reason: String,
    count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct JoinInfoDto {
    formats: Vec<String>,
    max_file_mib: u64,
}

/// The answer of one event pause or resume (MSW-113).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PauseEventDto {
    /// False when the call changed nothing. `reason` then says why.
    changed: bool,
    reason: Option<String>,
    /// The pause length on resume, in seconds.
    shift_secs: i64,
    event: EventSummaryDto,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventSummaryDto {
    id: String,
    name: String,
    mode: String,
    /// The event's stored IANA zone for every displayed deadline.
    host_timezone: String,
    stage: String,
    participants: usize,
    seeded: usize,
    fill_ins: usize,
    tracks: usize,
    round: u32,
    /// Exchange rounds R2..RN. Without a plan this is the live length: the
    /// host cap or seeds - 1, never more than seeds - 1.
    exchange_rounds: u32,
    /// All rounds: the seed round R1 plus the exchange rounds.
    total_rounds: u32,
    /// Compatibility with the pre-reform DTO. It equals `total_rounds`.
    rounds: u32,
    /// The exchange cap from the event settings, when the host set one.
    exchange_cap: Option<u32>,
    /// The most tracks one person can claim. The queue cap wins when set.
    claim_cap: usize,
    seed_round_open: bool,
    seed_deadline_at: Option<i64>,
    late_seed_count: usize,
    pack_id: Option<String>,
    /// D-117: pack or no pack. True once the host uploaded a starter pack.
    has_pack: bool,
    /// What moves between groups at a phase (D-044).
    rotation: &'static str,
    open_schedule: bool,
    handoff_policy: String,
    fill_in_flow: String,
    fill_in_window_hours: i64,
    fill_in_claim_window_hours: i64,
    /// The estimate for the first reveal instant, when the event can predict
    /// it. The label says "about" (D-067).
    reveal_estimate_at: Option<i64>,
    round_deadline_at: Option<i64>,
    /// The explicit event phase: setup, seed-round, seed-complete,
    /// exchange-round, between-rounds, rounds-complete, paused, or revealed.
    phase: String,
    /// The next round to open, when the phase waits for one.
    next_round: Option<u32>,
    /// When the event paused, for the banner's duration (MSW-113).
    paused_at: Option<i64>,
    /// The length of the pause from the server clock (MSW-285).
    paused_secs: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RosterLockDto {
    active: usize,
    /// Signups with no Round 1 track, dropped at the close (D-117).
    dropped: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundOpenDto {
    round: u32,
    offers: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackDto {
    id: String,
    filename: String,
    sha256: String,
    size: u64,
    locked: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LateSeedDto {
    id: String,
    display_name: String,
    track_code: String,
    created_at: i64,
    /// The host review of the seed (MSW-091).
    feasibility: LateSeedFeasibilityDto,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LateSeedFeasibilityDto {
    allowed: bool,
    reason_code: Option<&'static str>,
    reason: Option<&'static str>,
    claim_cap: Option<u32>,
    late_joiner_quota: Option<u32>,
    track_min_editors: Option<u32>,
}

fn late_seed_dto(db: &Db, seed: swap_db::LateSeedRecord, now: i64) -> Result<LateSeedDto, String> {
    let check = late_seed_feasibility(db, &seed.event_id, &seed.id, now)
        .map_err(|error| error.to_string())?;
    Ok(LateSeedDto {
        id: seed.id,
        display_name: seed.display_name,
        track_code: seed.track_code,
        created_at: seed.created_at,
        feasibility: LateSeedFeasibilityDto {
            allowed: check.allowed,
            reason_code: check.reason_code,
            reason: check.reason,
            claim_cap: check.claim_cap,
            late_joiner_quota: check.late_joiner_quota,
            track_min_editors: check.track_min_editors,
        },
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealDto {
    published: bool,
    blocked: Vec<PublishBlockerDto>,
    tracks: Vec<RevealTrackDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealTrackDto {
    track_code: String,
    seed_owner_name: String,
    seed_owner: String,
    entries: Vec<RevealEntryDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealEntryDto {
    round: u32,
    display_name: String,
    status: String,
    fill_in: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishBlockerDto {
    /// What stops the publish, in plain words, naming the exact turn.
    message: String,
    /// The turn that mission control opens, when the blocker is one turn.
    track_code: Option<String>,
    /// The domain round of that turn: R1 is the seed round.
    round_no: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealPackageDto {
    event_name: String,
    event_state: String,
    published: bool,
    /// What stops a publish now, in plain words. Empty when the engine would
    /// accept the reveal: no open assignment and every planned round opened.
    publish_blockers: Vec<PublishBlockerDto>,
    album: Vec<RevealShowTrackDto>,
    /// The exact channel messages that the reveal sends, in order.
    posts: Vec<String>,
    /// The size of the reveal ZIP, in bytes, when the app can build it (D-106).
    album_bytes: Option<u64>,
    /// The upload limit that the transport adapter reports (D-106).
    upload_limit: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealShowTrackDto {
    position: u32,
    track_code: String,
    title: Option<String>,
    seed_owner_id: String,
    seed_owner_name: String,
    credits: Vec<RevealShowCreditDto>,
    comments: Vec<RevealShowCommentDto>,
    versions: Vec<RevealShowVersionDto>,
    stats: RevealShowStatsDto,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealShowCreditDto {
    round: u32,
    participant_id: String,
    display_name: String,
    status: String,
    fill_in: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealShowCommentDto {
    id: String,
    participant_id: String,
    author_name: String,
    kind: String,
    body: String,
    created_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealShowVersionDto {
    version: u32,
    holder_id: String,
    holder_name: String,
    role: String,
    round: Option<u32>,
    file_id: String,
    extension: String,
    created_at: i64,
    playable: bool,
    final_version: bool,
    /// True for a version that a rewind kept as credited extra material (D-053).
    extra_material: bool,
    /// What this version holds and what its editor changed (D-102). The
    /// reveal page is the host's page, so the summary stays host-only until
    /// the host publishes (D-100).
    summary: Option<swap_engine::ChangeSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealShowStatsDto {
    edits: u32,
    fill_ins: u32,
    skips: u32,
    contributors: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BotHealthDto {
    status: String,
    label: String,
    detail: String,
    last_seen: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NextActionDto {
    eyebrow: String,
    title: String,
    detail: String,
    action_label: String,
    secondary_label: Option<String>,
    tone: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DecisionDto {
    id: String,
    kind: String,
    title: String,
    detail: String,
    due: String,
    action_label: String,
    assignment_id: Option<String>,
    decision_id: Option<String>,
    requested_hours: Option<i64>,
    deadline: Option<String>,
    new_deadline: Option<String>,
    /// The approved deadline in epoch seconds, so the UI formats it as it
    /// formats every other instant (R1 #16).
    new_deadline_at: Option<i64>,
    extensions_used: Option<i64>,
    due_at: Option<i64>,
    /// The track under decision, when one is known.
    track_code: Option<String>,
    /// The domain round number: R1 is the seed round, R2..RN are exchanges.
    round_no: Option<u32>,
    /// The host can re-offer the expired pair (MSW-085).
    can_reoffer: bool,
    /// The last holder of the track, when one exists.
    holder_name: Option<String>,
    /// The live state of that holder's assignment.
    holder_state: Option<String>,
    /// The holder's participant ID, so the UI can group a batch by person.
    holder_id: Option<String>,
    /// The outage window, on the welcome-back card (D-054).
    outage_from: Option<i64>,
    outage_to: Option<i64>,
    /// No fill-in candidate exists, so the card offers the pass instead of an
    /// appointment that cannot succeed (MSW-243).
    pass_only: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ActivityDto {
    id: String,
    at: String,
    actor: String,
    action: String,
    subject: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TimelineStepDto {
    id: String,
    label: String,
    caption: String,
    state: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EventFactDto {
    label: String,
    value: String,
}

/// The audit action as the host reads it. The stored action keeps its old
/// text, so a backup and an older app still match it; only the label says
/// "queue" (D-119).
fn audit_action_label(action: &str) -> String {
    let rest = action
        .strip_prefix("Async queue ")
        .or_else(|| action.strip_prefix("Async "));
    match rest {
        Some(rest) => format!("Queue {rest}"),
        None => action.to_string(),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntryDto {
    id: String,
    at: String,
    at_seconds: i64,
    actor: String,
    action: String,
    subject: String,
    reason: String,
    /// Before and after values for the action, when it changed a value.
    changes: Vec<AuditChangeDto>,
    /// The other recorded values, as plain label and text.
    details: Vec<AuditFieldDto>,
    code: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuditChangeDto {
    label: String,
    before: String,
    after: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuditFieldDto {
    label: String,
    value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NotificationsDto {
    deadlines: bool,
    bot_offline: bool,
    releases: bool,
}

impl Default for NotificationsDto {
    fn default() -> Self {
        Self {
            deadlines: true,
            bot_offline: true,
            releases: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsDto {
    pub(crate) bot_configured: bool,
    pub(crate) bot_identity: String,
    /// The bot owner, or the team owner. The default test message recipient.
    pub(crate) bot_owner_id: String,
    pub(crate) bot_owner_name: String,
    /// "Server Members Intent" at the save. The member picker needs it.
    pub(crate) bot_members_intent: bool,
    pub(crate) token_storage: String,
    pub(crate) guild_id: String,
    pub(crate) guild_name: String,
    pub(crate) announcement_channel_id: String,
    pub(crate) announcement_channel_name: String,
    pub(crate) reveal_channel_id: String,
    pub(crate) reveal_channel_name: String,
    /// The private host channel for host alerts and the bot status message.
    /// Empty: the app uses the announcement channel.
    pub(crate) host_channel_id: String,
    pub(crate) host_channel_name: String,
    pub(crate) dm_fallback: bool,
    timezone: String,
    retention_days: u32,
    theme: String,
    notifications: NotificationsDto,
}

impl Default for SettingsDto {
    fn default() -> Self {
        Self {
            bot_configured: false,
            bot_identity: String::new(),
            bot_owner_id: String::new(),
            bot_owner_name: String::new(),
            bot_members_intent: false,
            token_storage: "none".to_string(),
            guild_id: String::new(),
            guild_name: String::new(),
            announcement_channel_id: String::new(),
            announcement_channel_name: String::new(),
            reveal_channel_id: String::new(),
            reveal_channel_name: String::new(),
            host_channel_id: String::new(),
            host_channel_name: String::new(),
            dm_fallback: true,
            timezone: zone_or_utc(iana_time_zone::get_timezone().ok()),
            retention_days: 90,
            theme: "system".to_string(),
            notifications: NotificationsDto {
                deadlines: true,
                bot_offline: true,
                releases: true,
            },
        }
    }
}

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
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    TRAY_READY.store(true, Ordering::Relaxed);
    Ok(())
}

pub fn tray_ready() -> bool {
    TRAY_READY.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventDraftDto {
    name: String,
    mode: String,
    rounds: Option<u32>,
    claim_window_hours: i64,
    round_window_hours: i64,
    /// The last round's length (D-118). `None` keeps the stored value.
    #[serde(default)]
    final_round_window_hours: Option<i64>,
    group_mode: String,
    group_count: u32,
    group_size: u32,
    rotation: String,
    schedule_visibility: String,
    handoff_policy: String,
    queue_expected_songs: Option<u32>,
    queue_claims_per_participant: Option<u32>,
    queue_release_time: String,
    /// The host IANA zone for the release wall-clock time (MSW-087).
    #[serde(default)]
    host_timezone: String,
    /// `None` disables the claim reminder (MSW-086).
    #[serde(default)]
    claim_reminder_hours: Option<i64>,
    /// How the app answers a request for more time (D-118).
    #[serde(default)]
    extension_policy: swap_engine::ExtensionPolicy,
    /// D-117: the one host opt-in that moves a track without the host. `None`
    /// keeps every missed turn for the host.
    #[serde(default)]
    auto_skip_grace_hours: Option<u32>,
    #[serde(default)]
    fill_in_window_hours: Option<i64>,
    #[serde(default)]
    fill_in_claim_window_hours: Option<i64>,
    #[serde(default)]
    fill_in_flow: Option<FillInFlow>,
    /// Keep one status post in the announcement channel (MSW-196). The
    /// default is on. A missing value keeps the stored value.
    #[serde(default)]
    status_post: Option<bool>,
    /// Why the host changes the round length (MSW-114). The host picks one
    /// from a short list, and the audit entry carries it.
    #[serde(default)]
    round_length_reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupDataDto {
    first_run: bool,
    event: Option<EventSummaryDto>,
    draft: EventDraftDto,
    warnings: Vec<SetupWarningDto>,
    /// True when the roster lock or the reveal froze most settings (MSW-202).
    locked: bool,
    /// The plain phrase that says when the settings locked.
    locked_when: Option<String>,
    /// The setting keys that the form can still change.
    editable: Vec<String>,
    /// A note from the last save, such as a cleared plan (MSW-202).
    notice: Option<String>,
    /// The exchange rounds that a plan or an open round already needs. The
    /// rounds field refuses a lower number before the save can.
    min_exchange_rounds: u32,
    /// The module extensions the event takes, derived from the starter pack
    /// (D-087). The join preview quotes them.
    formats: Vec<String>,
    /// The exact pack DM, built by the engine (D-117: one pack kind).
    pack_preview: String,
    /// The shortest round that the phase chain allows (MSW-114).
    round_length_min_hours: i64,
    /// The longest allowed round (MSW-114).
    round_length_max_hours: i64,
    /// The first round that a length change moves. `None` when no round can
    /// change, and the form shows the control as read-only.
    round_length_from_round: Option<u32>,
    /// Why the round length control is read-only, when it is.
    round_length_locked_reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SetupWarningDto {
    id: String,
    tone: String,
    title: String,
    detail: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeopleDataDto {
    event: Option<EventSummaryDto>,
    rows: Vec<PersonRowDto>,
    /// The roster totals, from the engine. The People header reads these,
    /// never a second count of the rows.
    counts: RosterCountsDto,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct RosterCountsDto {
    active: usize,
    ready: usize,
    paused: usize,
    late: usize,
    editing: usize,
    gone: usize,
    fill_ins: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PersonRowDto {
    id: String,
    display_name: String,
    role: String,
    status: String,
    seed_track: Option<String>,
    timezone: String,
    max_handoffs: u32,
    /// Handoff turns the person has used or held, from the seen ledger.
    handoffs_used: usize,
    /// When the person joined, UTC seconds.
    joined_at: i64,
    delivery_risk: bool,
    away: Vec<AwayDto>,
    /// The bot asked a person who left to come back, and the person has not
    /// answered yet (D-051).
    restore_pending: bool,
    /// When a pending restore invite expires, in UTC seconds.
    restore_expires_at: Option<i64>,
    /// The person's expired offers. D-117: it only lowers their fill-in
    /// priority; it never blocks an offer.
    expiry_count: u32,
    /// The person holds a track past its deadline.
    late: bool,
    /// The track the person holds now, when one exists.
    holding: Option<HoldingDto>,
    /// An open offer that the person has not claimed yet.
    offer: Option<HoldingDto>,
    /// A turn the person submitted, before the track moves on.
    submitted: Option<HoldingDto>,
    /// MSW-246: whether the host can nudge this person now, and why not.
    nudge: NudgeDto,
    /// MSW-116: the other account of this person, when a link is open.
    linked_name: Option<String>,
    /// D-110: a block covers this person in this event. A blocked person
    /// cannot be restored until the host lifts the block.
    blocked: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NudgeDto {
    allowed: bool,
    reason: Option<String>,
    /// The last nudge for this turn, in UTC seconds.
    last_at: Option<i64>,
}

/// MSW-246: the re-check before the host adds a person mid-event.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddPersonCheckDto {
    allowed: bool,
    name: String,
    /// The round the person starts in, as people see it: R2 is the first
    /// editing round.
    start_round: u32,
    /// True when the person takes fill-in turns because the plan is set.
    fill_in: bool,
    reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HoldingDto {
    track_code: String,
    /// The domain round number: R1 is the seed round.
    round_no: u32,
    /// The assignment state in plain words.
    state: String,
    due_at: Option<i64>,
    /// The host added the current version after the deadline (MSW-201).
    late_added_by_host: bool,
}

/// The assignment state after the host adds a file for a person (MSW-201).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantTurnDto {
    participant_id: String,
    display_name: String,
    track_code: String,
    round: u32,
    state: String,
    due_at: Option<i64>,
    submitted_at: Option<i64>,
    version: u32,
    late_added_by_host: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AwayDto {
    id: String,
    starts_at: i64,
    ends_at: i64,
    note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanDataDto {
    status: String,
    event: Option<EventSummaryDto>,
    version: u32,
    exchange_rounds: u32,
    total_rounds: u32,
    gaps: u32,
    handoff_policy: String,
    open_schedule: bool,
    tracks: usize,
    participants: usize,
    committed: bool,
    matrix: Vec<MatrixTrackDto>,
    seed_owners: Vec<SeedOwnerDto>,
    graph: GraphDto,
    groups: Vec<PlannerGroupDto>,
    phases: Vec<PlannerPhaseDto>,
    warnings: Vec<PlannerWarningDto>,
    /// MSW-107: why the independent plan check refuses the lock, or null.
    lock_check: Option<PlanBlockDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanBlockDto {
    round: u32,
    reason: String,
    message: String,
    /// The blocking tracks of a verified Hall certificate; empty otherwise.
    tracks: Vec<String>,
    /// Every person who can still take one of `tracks`; fewer than `tracks`.
    eligible: Vec<String>,
    /// The empty cells when the plan has gaps (MSW-217).
    holes: Vec<PlanHoleDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanHoleDto {
    /// The round number as people see it (R2 is the first exchange round).
    round: u32,
    track_code: String,
}

impl From<swap_engine::PlanBlock> for PlanBlockDto {
    fn from(block: swap_engine::PlanBlock) -> Self {
        Self {
            message: block.to_string(),
            round: block.round_no,
            reason: block.reason,
            tracks: block.tracks,
            eligible: block.eligible,
            holes: block
                .holes
                .into_iter()
                .map(|hole| PlanHoleDto {
                    round: hole.round_no,
                    track_code: hole.track_code,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SeedOwnerDto {
    track_code: String,
    owner_id: String,
    owner_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MatrixTrackDto {
    track_code: String,
    owner_id: String,
    owner_group: String,
    cells: Vec<PlanCellDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEditCandidateDto {
    participant_id: String,
    participant_name: String,
    current_track: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanCellDto {
    round: u32,
    track_code: String,
    participant_id: String,
    participant_name: String,
    /// The live state of the planned holder's assignment, when one exists.
    assignment_state: Option<String>,
    /// True when the host can appoint a fill-in for this cell now.
    fill_in_available: bool,
}

/// One stable label for an assignment state, shared by the plan matrix and the
/// mission-control decision card.
fn assignment_state_label(status: AssignmentStatus) -> &'static str {
    match status {
        AssignmentStatus::Offered => "offered",
        AssignmentStatus::Claimed => "claimed",
        AssignmentStatus::Submitted => "submitted",
        AssignmentStatus::SkippedBeforeClaim => "skipped before claim",
        AssignmentStatus::SkippedAfterClaim => "skipped after claim",
        AssignmentStatus::Expired => "offer expired",
        AssignmentStatus::Overdue => "overdue",
        AssignmentStatus::Revoked => "revoked",
        AssignmentStatus::Superseded => "superseded",
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GraphDto {
    round: u32,
    edges: Vec<GraphEdgeDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GraphEdgeDto {
    track_code: String,
    participant_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlannerGroupDto {
    name: String,
    size: usize,
    tracks: usize,
    track_codes: Vec<String>,
    participants: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlannerPhaseDto {
    index: u32,
    start_round: u32,
    rounds: u32,
    global_pool: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlannerWarningDto {
    id: String,
    severity: String,
    title: String,
    detail: String,
}

/// The settings of an event from the setup form. The form carries the
/// schedule, the pack, and the queue settings. A field that the form does not
/// show keeps its value from `base` (MSW-202).
fn settings_from_draft(draft: &EventDraftDto, base: &EventSettings) -> EventSettings {
    let mode = if draft.mode == "Queue" {
        Mode::Queue
    } else {
        Mode::Classic
    };
    EventSettings {
        mode,
        rounds: draft.rounds,
        claim_window_secs: (draft.claim_window_hours.max(1)) * 3600,
        round_window_secs: (draft.round_window_hours.max(1)) * 3600,
        group_mode: Some(draft.group_mode.clone()),
        group_count: Some(draft.group_count),
        group_size: Some(draft.group_size),
        rotation: Some(draft.rotation.clone()),
        schedule_visibility: Some(draft.schedule_visibility.clone()),
        handoff_policy: Some(draft.handoff_policy.clone()),
        queue_expected_songs: draft.queue_expected_songs,
        queue_claims_per_participant: draft.queue_claims_per_participant,
        queue_release_time: Some(draft.queue_release_time.clone()),
        host_timezone: (!draft.host_timezone.trim().is_empty())
            .then(|| draft.host_timezone.clone()),
        // The claim reminder is a queue setting. A classic draft can still
        // carry a stale value after the host switches the mode (MSW-086).
        claim_reminder_secs: draft
            .claim_reminder_hours
            .filter(|_| mode == Mode::Queue)
            .map(|hours| hours * 3600),
        final_round_window_secs: draft
            .final_round_window_hours
            .map(|hours| hours.max(1) * 3600)
            .unwrap_or(base.final_round_window_secs),
        extension_policy: draft.extension_policy,
        auto_skip_grace_hours: draft.auto_skip_grace_hours.filter(|hours| *hours > 0),
        fill_in_window_secs: draft.fill_in_window_hours.unwrap_or(24) * 3600,
        fill_in_claim_window_secs: draft.fill_in_claim_window_hours.unwrap_or(6) * 3600,
        fill_in_flow: draft.fill_in_flow.unwrap_or_default(),
        status_post: draft.status_post.unwrap_or(base.status_post),
        // shortcut: the setup UI has no skip visibility control, add one when setup gains reveal options
        ..base.clone()
    }
}

fn default_draft() -> EventDraftDto {
    EventDraftDto {
        name: String::new(),
        mode: "Classic".to_string(),
        rounds: None,
        claim_window_hours: 24,
        round_window_hours: 24,
        final_round_window_hours: Some(24),
        group_mode: "Lookup".to_string(),
        group_count: 1,
        group_size: 5,
        rotation: "Participants".to_string(),
        schedule_visibility: "Hidden".to_string(),
        handoff_policy: "Strict".to_string(),
        queue_expected_songs: None,
        queue_claims_per_participant: None,
        queue_release_time: "18:00".to_string(),
        host_timezone: "Europe/Stockholm".to_string(),
        claim_reminder_hours: Some(12),
        extension_policy: swap_engine::ExtensionPolicy::AskHost,
        auto_skip_grace_hours: None,
        fill_in_window_hours: Some(24),
        fill_in_claim_window_hours: Some(6),
        fill_in_flow: Some(FillInFlow::HostAppoints),
        status_post: Some(true),
        round_length_reason: "group_needs_time".to_string(),
    }
}

fn draft_from(event: &EventRecord, settings: &EventSettings) -> EventDraftDto {
    let settings = settings.clone().normalized();
    EventDraftDto {
        name: event.name.clone(),
        mode: match settings.mode {
            Mode::Classic => "Classic".to_string(),
            Mode::Queue => "Queue".to_string(),
        },
        rounds: settings.rounds,
        claim_window_hours: settings.claim_window_secs / 3600,
        round_window_hours: settings.round_window_secs / 3600,
        final_round_window_hours: Some(settings.final_round_window_secs / 3600),
        group_mode: settings
            .group_mode
            .clone()
            .unwrap_or_else(|| "Lookup".to_string()),
        group_count: settings.group_count.unwrap_or(1),
        group_size: settings.group_size.unwrap_or(5),
        rotation: settings
            .rotation
            .clone()
            .unwrap_or_else(|| "Participants".to_string()),
        schedule_visibility: settings
            .schedule_visibility
            .clone()
            .unwrap_or_else(|| "Hidden".to_string()),
        handoff_policy: settings
            .handoff_policy
            .clone()
            .unwrap_or_else(|| "Strict".to_string()),
        queue_expected_songs: settings.queue_expected_songs,
        queue_claims_per_participant: settings.queue_claims_per_participant,
        queue_release_time: settings
            .queue_release_time
            .clone()
            .unwrap_or_else(|| "18:00".to_string()),
        host_timezone: settings
            .host_timezone
            .clone()
            .unwrap_or_else(|| "UTC".to_string()),
        claim_reminder_hours: settings.claim_reminder_secs.map(|secs| secs / 3600),
        extension_policy: settings.extension_policy,
        auto_skip_grace_hours: settings.auto_skip_grace_hours,
        fill_in_window_hours: Some(settings.fill_in_window_secs / 3600),
        fill_in_claim_window_hours: Some(settings.fill_in_claim_window_secs / 3600),
        fill_in_flow: Some(settings.fill_in_flow),
        status_post: Some(settings.status_post),
        round_length_reason: "group_needs_time".to_string(),
    }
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

fn summary(db: &Db, event: &EventRecord) -> Result<EventSummaryDto, String> {
    let participants =
        ParticipantRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let tracks =
        TrackRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let plan = PlanRepo::latest(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let assignments =
        AssignmentRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let current_exchange = current_exchange_index(db, &event.id)?;
    let seed_round = RoundRepo::get(db.conn(), &event.id, 1).map_err(|error| error.to_string())?;
    let seed_round_open = seed_round
        .as_ref()
        .is_some_and(|round| round.status == RoundStatus::Open);
    let seed_deadline_at = seed_round.as_ref().and_then(|round| round.deadline_at);
    let late_seed_count = LateSeedRepo::list_pending(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .len();
    let pack_id = PackRepo::get_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .map(|pack| pack.id);
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    let active = swap_engine::counts::people(&participants);
    let fill_ins = swap_engine::counts::fill_ins(&participants);
    // MSW-285: one round rule. The plan fixes it; before a plan the seed
    // count and the host cap decide.
    let exchange_rounds = swap_engine::counts::exchange_rounds(
        plan.as_ref().map(|plan| plan.rounds),
        tracks.len(),
        settings.rounds,
    );
    let total_rounds = swap_engine::counts::total_rounds(
        plan.as_ref().map(|plan| plan.rounds),
        seed_round.is_some(),
        tracks.len(),
        settings.rounds,
    );
    let claim_cap = match settings.mode {
        Mode::Queue => {
            swap_engine::counts::claim_cap(settings.queue_claims_per_participant, tracks.len())
        }
        // A classic person edits one track per editing round.
        Mode::Classic if exchange_rounds > 0 => exchange_rounds.min(20) as usize,
        Mode::Classic => 20,
    };
    let round = if seed_round_open {
        1
    } else if current_exchange > 0 {
        current_exchange + 1
    } else if seed_round.is_some() {
        // The seed round is Round 1, complete, before Round 2 opens. Never
        // "Round 0 complete" (MSW-253).
        1
    } else {
        0
    };
    // The current round is complete apart from stranded turns when the only
    // unresolved turns are tracks that no person can take (MSW-253). Then
    // nothing is open and the next step is the next round.
    let stranded_only = if current_exchange > 0 && settings.mode == Mode::Classic {
        let turns = unresolved_turns(db, &event.id, current_exchange - 1)
            .map_err(|error| error.to_string())?;
        !turns.is_empty()
            && turns
                .iter()
                .all(|turn| turn_is_stranded(db, &event.id, turn))
    } else {
        false
    };
    let round_deadline_at = if seed_round_open {
        seed_deadline_at
    } else if round >= 2 {
        // The round ends when its last open turn ends. An extension or a
        // fill-in can carry a turn past the nominal round row, and the host
        // must read the same close in the header, the calm line, and facts.
        let nominal = RoundRepo::get(db.conn(), &event.id, round)
            .map_err(|error| error.to_string())?
            .and_then(|record| record.deadline_at);
        let latest_turn = assignments
            .iter()
            .filter(|assignment| assignment.round + 2 == round)
            .filter(|assignment| {
                matches!(
                    assignment.status,
                    AssignmentStatus::Offered
                        | AssignmentStatus::Claimed
                        | AssignmentStatus::Overdue
                )
            })
            .filter_map(|assignment| assignment.due_at)
            .max();
        nominal.max(latest_turn)
    } else {
        None
    };
    let round_open = assignments.iter().any(|assignment| {
        matches!(
            assignment.status,
            AssignmentStatus::Offered | AssignmentStatus::Claimed | AssignmentStatus::Overdue
        )
    }) || (!seed_round_open
        && current_exchange > 0
        && !stranded_only
        && !unresolved_turns(db, &event.id, current_exchange - 1)
            .map(|turns| turns.is_empty())
            .unwrap_or(true));
    let (phase, next_round) = event_phase(
        event.state,
        seed_round_open,
        seed_round.is_some(),
        current_exchange,
        exchange_rounds,
        round_open,
    );
    Ok(EventSummaryDto {
        id: event.id.clone(),
        name: event.name.clone(),
        mode: match settings.mode {
            Mode::Classic => "Classic".to_string(),
            Mode::Queue => "Queue".to_string(),
        },
        host_timezone: settings
            .host_timezone
            .clone()
            .unwrap_or_else(|| "UTC".to_string()),
        stage: match event.state {
            EventState::Draft => "Setup",
            EventState::Signup => "Join phase",
            EventState::ScheduleReview => "Schedule review",
            EventState::Active => "Active",
            EventState::Paused => "Paused",
            EventState::Reveal | EventState::Archived => "Reveal",
        }
        .to_string(),
        participants: active,
        // A leaver's track is still in the album, but it is not a seed that
        // can be locked. "Every seed is in" must look at present seeders.
        seeded: swap_engine::counts::active_seeders(&participants),
        fill_ins,
        tracks: tracks.len(),
        round,
        exchange_rounds,
        total_rounds,
        rounds: total_rounds,
        exchange_cap: settings.rounds,
        claim_cap,
        seed_round_open,
        seed_deadline_at,
        late_seed_count,
        has_pack: pack_id.is_some(),
        pack_id,
        rotation: match settings.rotation() {
            swap_core::GroupRotation::Participants => "Participants",
            swap_core::GroupRotation::TrackPools => "Track pools",
            swap_core::GroupRotation::MergeResplit => "Merge/re-split",
        },
        open_schedule: settings.schedule_visibility.as_deref() == Some("Open"),
        handoff_policy: settings
            .handoff_policy
            .clone()
            .unwrap_or_else(|| "Strict".to_string()),
        fill_in_flow: match settings.fill_in_flow {
            swap_engine::FillInFlow::HostAppoints => "host_appoints",
            swap_engine::FillInFlow::AutoChain => "auto_chain",
            swap_engine::FillInFlow::HostList => "host_list",
        }
        .to_string(),
        fill_in_window_hours: settings.fill_in_window_secs / 3600,
        fill_in_claim_window_hours: settings.fill_in_claim_window_secs / 3600,
        reveal_estimate_at: reveal_estimate(
            phase,
            now_secs(),
            round,
            exchange_rounds,
            round_deadline_at,
            seed_deadline_at,
            settings.round_window_secs,
            settings.final_round_window_secs,
        ),
        round_deadline_at,
        phase: phase.to_string(),
        next_round,
        paused_at: if event.state == EventState::Paused {
            paused_since(db, &event.id).map_err(|error| error.to_string())?
        } else {
            None
        },
        paused_secs: if event.state == EventState::Paused {
            paused_since(db, &event.id)
                .map_err(|error| error.to_string())?
                .map(|paused_at| swap_engine::counts::pause_secs(now_secs(), paused_at))
        } else {
            None
        },
    })
}

/// The next action after the last round: the reveal, or the channel map
/// when no reveal channel is mapped yet.
fn reveal_next_action(reveal_channel_mapped: bool) -> NextActionDto {
    if reveal_channel_mapped {
        NextActionDto {
            eyebrow: "Next action".to_string(),
            title: "Reveal the event".to_string(),
            detail: "Every planned round is complete. Reveal publishes the credits to the reveal channel.".to_string(),
            action_label: "Reveal event".to_string(),
            secondary_label: None,
            tone: "attention".to_string(),
        }
    } else {
        NextActionDto {
            eyebrow: "Next action".to_string(),
            title: "Map the reveal channel".to_string(),
            detail: "Every planned round is complete. Map the reveal channel before you reveal the event.".to_string(),
            action_label: "Map the reveal channel".to_string(),
            secondary_label: None,
            tone: "attention".to_string(),
        }
    }
}

/// Name the phase explicitly instead of overloading round 0. `opened` is the
/// number of exchange rounds opened so far.
fn event_phase(
    state: EventState,
    seed_round_open: bool,
    seed_round_exists: bool,
    opened: u32,
    exchange_rounds: u32,
    round_open: bool,
) -> (&'static str, Option<u32>) {
    match state {
        EventState::Draft if !seed_round_exists => ("setup", None),
        EventState::Reveal | EventState::Archived => ("revealed", None),
        EventState::Paused => ("paused", None),
        _ if seed_round_open => ("seed-round", None),
        EventState::Active if round_open => ("exchange-round", None),
        EventState::Active if opened < exchange_rounds => ("between-rounds", Some(opened + 2)),
        EventState::Active => ("rounds-complete", None),
        _ if opened == 0 => ("seed-complete", Some(2)),
        _ => ("between-rounds", Some(opened + 2)),
    }
}

/// The first possible reveal instant, from the current phase (D-067). Future
/// exchange rounds use the event windows; the final exchange round uses the
/// final window. The caller labels the result as an estimate.
#[allow(clippy::too_many_arguments)]
fn reveal_estimate(
    phase: &str,
    now: i64,
    round: u32,
    exchange_rounds: u32,
    round_deadline_at: Option<i64>,
    seed_deadline_at: Option<i64>,
    round_window_secs: i64,
    final_round_window_secs: i64,
) -> Option<i64> {
    if exchange_rounds == 0 {
        return None;
    }
    let normal = round_window_secs.max(1);
    let final_window = final_round_window_secs.max(1);
    let after = |remaining: u32| {
        if remaining == 0 {
            0
        } else {
            normal * i64::from(remaining - 1) + final_window
        }
    };
    match phase {
        "seed-round" => seed_deadline_at.map(|deadline| deadline + after(exchange_rounds)),
        "seed-complete" => Some(now + after(exchange_rounds)),
        "exchange-round" => {
            let remaining_after = exchange_rounds.saturating_sub(round.saturating_sub(1));
            Some(round_deadline_at.unwrap_or(now) + after(remaining_after))
        }
        "between-rounds" => {
            let remaining_after = exchange_rounds.saturating_sub(round.saturating_sub(1));
            Some(now + after(remaining_after))
        }
        "rounds-complete" => Some(now),
        _ => None,
    }
}

#[tauri::command]
pub async fn host_event_setup(app: AppHandle) -> Result<SetupDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let host_settings = read_settings(&app).unwrap_or_default();
        setup_data(&db, &host_settings.timezone)
    })
    .await
}

fn setup_data(db: &Db, host_timezone: &str) -> Result<SetupDataDto, String> {
    let Some(event) = current_event(db)? else {
        let mut draft = default_draft();
        draft.host_timezone = host_timezone.to_string();
        let bounds = swap_engine::round_length::min_length(&EventSettings::default());
        let formats: Vec<String> = swap_files::DEFAULT_EXTENSIONS
            .iter()
            .map(|value| (*value).to_string())
            .collect();
        let pack_preview = swap_engine::pack_preview("pack.zip", &formats);
        return Ok(SetupDataDto {
            first_run: true,
            event: None,
            draft,
            warnings: Vec::new(),
            locked: false,
            locked_when: None,
            editable: editable_keys(SettingsLock::Open),
            notice: None,
            min_exchange_rounds: 0,
            formats,
            pack_preview,
            round_length_min_hours: bounds / 3_600,
            round_length_max_hours: swap_engine::MAX_ROUND_SECS / 3_600,
            round_length_from_round: Some(2),
            round_length_locked_reason: None,
        });
    };
    let settings: EventSettings = serde_json::from_str::<EventSettings>(&event.settings_json)
        .unwrap_or_default()
        .normalized();
    let lock = SettingsLock::of(event.state);
    let bound =
        swap_engine::round_length_bound(db, &event.id).map_err(|error| error.to_string())?;
    let mut editable = editable_keys(lock);
    // MSW-114: the length changes from the next unopened round. When no round
    // is left, the control is read-only and names the reason.
    let mut round_length_locked_reason = None;
    if editable.iter().any(|key| key == "round_length")
        && settings.mode == Mode::Queue
        && matches!(event.state, EventState::Active | EventState::Paused)
    {
        // D-033: a queue claim and edit window lock when the queue starts.
        editable.retain(|key| key != "round_length");
        round_length_locked_reason =
            Some("The queue has started, so the claim and edit windows stay.".to_string());
    }
    if editable.iter().any(|key| key == "round_length") && bound.from_round.is_none() {
        editable.retain(|key| key != "round_length");
        round_length_locked_reason = Some(if lock == SettingsLock::Revealed {
            "The event is revealed, so the round length stays.".to_string()
        } else {
            "Every round is open or closed, so the round length stays.".to_string()
        });
    }
    Ok(SetupDataDto {
        first_run: false,
        event: Some(summary(db, &event)?),
        draft: draft_from(&event, &settings),
        warnings: Vec::new(),
        locked: lock != SettingsLock::Open,
        locked_when: lock.when().map(str::to_string),
        editable,
        notice: None,
        min_exchange_rounds: min_exchange_rounds(db, &event)?,
        formats: settings.track_extensions(),
        pack_preview: {
            let filename = PackRepo::get_for_event(db.conn(), &event.id)
                .ok()
                .flatten()
                .map(|pack| pack.filename)
                .unwrap_or_else(|| "pack.zip".to_string());
            swap_engine::pack_preview(&filename, &settings.track_extensions())
        },
        round_length_min_hours: bound.min_secs / 3_600,
        round_length_max_hours: bound.max_secs / 3_600,
        round_length_from_round: bound.from_round,
        round_length_locked_reason,
    })
}

/// The exchange rounds that the engine will not drop: the latest plan's
/// rounds, or the rounds that already opened, whichever is larger.
fn min_exchange_rounds(db: &Db, event: &EventRecord) -> Result<u32, String> {
    let planned = PlanRepo::latest(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .map(|plan| plan.rounds)
        .unwrap_or(0);
    let opened = RoundRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .iter()
        .filter(|round| round.kind == RoundKind::Exchange && round.status != RoundStatus::Planned)
        .count() as u32;
    Ok(planned.max(opened))
}

fn editable_keys(lock: SettingsLock) -> Vec<String> {
    editable_fields(lock)
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// Save the current event settings. The engine owns the lock rules and the
/// audit entries (MSW-202).
#[tauri::command]
pub async fn host_update_event(
    app: AppHandle,
    draft: EventDraftDto,
) -> Result<SetupDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let host_settings = read_settings(&app).unwrap_or_default();
        let data = update_host_event(&db, draft, &host_settings.timezone);
        if data.is_ok() {
            #[cfg(feature = "live")]
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        data
    })
    .await
}

fn update_host_event(
    db: &Db,
    draft: EventDraftDto,
    host_timezone: &str,
) -> Result<SetupDataDto, String> {
    let event = current_event(db)?
        .ok_or_else(|| "There is no event to change. Create one first.".to_string())?;
    let current: EventSettings = serde_json::from_str::<EventSettings>(&event.settings_json)
        .unwrap_or_default()
        .normalized();
    let next = settings_from_draft(&draft, &current);
    let reason = swap_engine::round_length::RoundLengthReason::parse(&draft.round_length_reason);
    let outcome = update_event_settings(
        db,
        &event.id,
        &draft.name,
        &next,
        "Host",
        reason,
        now_secs(),
    )
    .map_err(action_error)?;
    let mut data = setup_data(db, host_timezone)?;
    data.notice = outcome.notice;
    Ok(data)
}

/// The host claims an open offer for a person who cannot use Discord.
#[tauri::command]
pub async fn host_claim_for_participant(
    app: AppHandle,
    user_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let store = open_store(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        claim_for_participant(&db, &store, &event.id, &user_id, now_secs())?;
        #[cfg(feature = "live")]
        {
            let live = app.state::<crate::live_runtime::LiveRuntime>();
            live.refresh_cards(&event.id, std::slice::from_ref(&user_id));
            live.wake();
        }
        people_data(&db)
    })
    .await
}

fn claim_for_participant(
    db: &Db,
    store: &swap_files::BlobStore,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<(), String> {
    let assignment = AssignmentRepo::list_active(db.conn(), event_id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|turn| turn.participant_id == user_id && turn.status == AssignmentStatus::Offered)
        .ok_or_else(|| "That person has no open offer to claim.".to_string())?;
    let outcome = claim(db, store, event_id, &assignment.id, user_id, now)
        .map_err(|error| error.to_string())?;
    let due = outcome.due_at;
    let name = ParticipantRepo::get(db.conn(), event_id, user_id)
        .map_err(|error| error.to_string())?
        .map(|person| person.display_name)
        .unwrap_or_else(|| "A participant".to_string());
    AuditRepo::insert(
        db.conn(),
        event_id,
        now,
        "Host",
        "Offer claimed for participant",
        Some(&name),
        &serde_json::json!({
            "participantId": user_id,
            "assignmentId": assignment.id,
            "trackCode": assignment.track_code,
            "onBehalf": true,
        })
        .to_string(),
    )
    .map_err(|error| error.to_string())?;
    swap_engine::delivery::proxy_dm(
        db.conn(),
        event_id,
        user_id,
        &format!(
            "The host claimed {} for you. The file and the track card arrive here.",
            your_track(db, event_id, assignment.round)
        ),
        now,
    )
    .map_err(|error| error.to_string())?;
    // The first card is a durable outbox row. A bot that is offline sends it
    // when it starts; later edits reuse the message id it records.
    {
        let event = EventRepo::get(db.conn(), event_id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "there is no event".to_string())?;
        let paused = ParticipantRepo::get(db.conn(), event_id, user_id)
            .map_err(|error| error.to_string())?
            .is_some_and(|person| person.readiness == swap_core::Readiness::Paused);
        let can_extend = DeadlineRepo::get(db.conn(), &assignment.id)
            .map_err(|error| error.to_string())?
            .map(|deadline| deadline.extension_count < swap_engine::engine::MAX_EXTENSIONS)
            .unwrap_or(true);
        // D-113: no code in a participant message; the engine names the turn.
        let content = format!("{}: Due <t:{due}:f>", event.name);
        let buttons = swap_engine::preferences::track_card_buttons(
            event_id,
            &assignment.id,
            &assignment.track_code,
            due,
            paused,
            can_extend,
        );
        swap_engine::delivery::proxy_track_card(
            db.conn(),
            event_id,
            user_id,
            &content,
            buttons,
            now,
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// The host asks for an extension for a person. The normal rule applies: the
/// first 6 hours on a claimed turn apply at once; later asks wait for a host
/// decision card.
#[tauri::command]
pub async fn host_extend_for_participant(
    app: AppHandle,
    user_id: String,
    hours: i64,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let assignment = AssignmentRepo::latest_for_participant(db.conn(), &event.id, &user_id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "That person has no open turn.".to_string())?;
        let now = now_secs();
        let outcome = request_extension(&db, &event.id, &user_id, hours, now, false)
            .map_err(|error| error.to_string())?;
        let name = ParticipantRepo::get(db.conn(), &event.id, &user_id)
            .map_err(|error| error.to_string())?
            .map(|person| person.display_name)
            .unwrap_or_else(|| "A participant".to_string());
        AuditRepo::insert(
            db.conn(),
            &event.id,
            now,
            "Host",
            "Extension asked for participant",
            Some(&name),
            &serde_json::json!({
                "participantId": user_id,
                "trackCode": assignment.track_code,
                "hours": hours,
                "status": format!("{:?}", outcome.status),
                "onBehalf": true,
            })
            .to_string(),
        )
        .map_err(|error| error.to_string())?;
        let content = match outcome.status {
            swap_engine::ExtensionStatus::Approved => format!(
                "The host added {} to {}. The deadline is <t:{}:f>.",
                if hours == 1 {
                    "1 hour".to_string()
                } else {
                    format!("{hours} hours")
                },
                your_track(&db, &event.id, assignment.round),
                outcome.due_at.unwrap_or(now)
            ),
            swap_engine::ExtensionStatus::PendingHost => format!(
                "The host asked for {} more hours for {}. You get a message when the host decides.",
                if hours == 1 {
                    "1 hour".to_string()
                } else {
                    format!("{hours} hours")
                },
                your_track(&db, &event.id, assignment.round)
            ),
            swap_engine::ExtensionStatus::Refused => format!(
                "No more extensions are available for {}.",
                your_track(&db, &event.id, assignment.round)
            ),
        };
        swap_engine::delivery::proxy_dm(db.conn(), &event.id, &user_id, &content, now)
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        {
            let live = app.state::<crate::live_runtime::LiveRuntime>();
            live.refresh_cards(&event.id, std::slice::from_ref(&user_id));
            live.wake();
        }
        people_data(&db)
    })
    .await
}

/// The host adds a seed for an existing signed-up person.
#[tauri::command]
pub async fn host_add_seed_for_participant(
    app: AppHandle,
    user_id: String,
    seed_path: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let settings: EventSettings =
            serde_json::from_str(&event.settings_json).unwrap_or_default();
        let timezone = settings
            .host_timezone
            .clone()
            .unwrap_or_else(|| "UTC".to_string());
        let participant = ParticipantRepo::get(db.conn(), &event.id, &user_id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "That person is not in this event.".to_string())?;
        if participant.membership != Membership::SignedUp {
            return Err("That person already has a seed.".to_string());
        }
        let bytes = fs::read(&seed_path)
            .map_err(|_| "That seed file cannot be read. Choose it again.".to_string())?;
        let filename = Path::new(&seed_path)
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "That seed file name cannot be used.".to_string())?;
        let store = open_store(&app)?;
        let preparer = app.state::<crate::audio::AudioSupport>().preparer();
        swap_engine::add_seeded_person_as(
            &db,
            &store,
            &preparer,
            &swap_engine::JoinRequest {
                event_id: &event.id,
                user_id: &user_id,
                display_name: &participant.display_name,
                timezone: &timezone,
                max_handoffs: participant.max_handoffs,
                filename,
                bytes: &bytes,
            },
            now_secs(),
        )
        .map_err(|error| error.to_string())?;
        people_data(&db)
    })
    .await
}

/// The host skips a turn for a person who cannot use Discord.
#[tauri::command]
pub async fn host_skip_for_participant(
    app: AppHandle,
    user_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        skip_for_participant(&db, &event.id, &user_id, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        {
            let live = app.state::<crate::live_runtime::LiveRuntime>();
            live.refresh_cards(&event.id, std::slice::from_ref(&user_id));
            live.wake();
        }
        people_data(&db)
    })
    .await
}

#[tauri::command]
pub async fn host_set_participant_paused(
    app: AppHandle,
    user_id: String,
    paused: bool,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let data = set_participant_paused(&db, &user_id, paused)?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>()
            .refresh_cards(&event.id, std::slice::from_ref(&user_id));
        Ok(data)
    })
    .await
}

/// The host raises one claim cap after a strict plan is refused (MSW-237).
#[tauri::command]
pub async fn host_set_claim_cap(
    app: AppHandle,
    user_id: String,
    claim_cap: u32,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        swap_engine::preferences::set_claim_cap_by_host(
            &db,
            &event.id,
            &user_id,
            claim_cap,
            now_secs(),
        )
        .map_err(|error| error.to_string())?;
        people_data(&db)
    })
    .await
}

fn set_participant_paused(db: &Db, user_id: &str, paused: bool) -> Result<PeopleDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let mut participant = ParticipantRepo::get(db.conn(), &event.id, user_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "the participant is not in this event".to_string())?;
    if matches!(
        participant.membership,
        Membership::Left | Membership::Removed
    ) {
        return Err("the participant has left the event".to_string());
    }
    let now = now_secs();
    let transaction = db
        .conn()
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    participant.readiness = if paused {
        swap_core::Readiness::Paused
    } else {
        swap_core::Readiness::Ready
    };
    participant.updated_at = now;
    ParticipantRepo::upsert(&transaction, &participant).map_err(|error| error.to_string())?;
    AuditRepo::insert(
        &transaction,
        &event.id,
        now,
        "Host",
        if paused {
            "Participant paused"
        } else {
            "Participant resumed"
        },
        Some(&participant.display_name),
        // D-117: a resume keeps the expiry count; it only sets priority.
        &serde_json::json!({}).to_string(),
    )
    .map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;
    people_data(db)
}

/// D-051: the host marks a person as left. The UI asks twice first.
#[tauri::command]
pub async fn host_mark_participant_left(
    app: AppHandle,
    user_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let people = mark_participant_left(&db, &user_id)?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(people)
    })
    .await
}

fn mark_participant_left(db: &Db, user_id: &str) -> Result<PeopleDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    leave_event(db, &event.id, user_id, LeaveActor::Host, now_secs()).map_err(
        |error| match error {
            EngineError::ParticipantLeft => "the participant has already left".to_string(),
            other => other.to_string(),
        },
    )?;
    people_data(db)
}

/// D-051: the host asks a person who left to come back. The bot sends one DM
/// with Confirm and Decline. The UI asks twice first.
#[tauri::command]
pub async fn host_restore_participant(
    app: AppHandle,
    user_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let people = restore_participant(&db, &user_id)?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(people)
    })
    .await
}

fn restore_participant(db: &Db, user_id: &str) -> Result<PeopleDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    request_restore(db, &event.id, user_id, now_secs()).map_err(|error| error.to_string())?;
    people_data(db)
}

/// D-058, MSW-116: the host removes a person without their consent. The
/// removal revokes an open turn and keeps the seed and the credits. The reason
/// stays in the audit log; the person reads one plain message.
#[tauri::command]
pub async fn host_answer_restore(
    app: AppHandle,
    user_id: String,
    approve: bool,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        swap_engine::answer_restore(&db, &event.id, &user_id, approve, now_secs())
            .map_err(|error| error.to_string())?;
        people_data(&db)
    })
    .await
}

#[tauri::command]
pub async fn host_cancel_restore(app: AppHandle, user_id: String) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        cancel_restore(&db, &event.id, &user_id, now_secs()).map_err(|error| error.to_string())?;
        people_data(&db)
    })
    .await
}

#[tauri::command]
pub async fn host_remove_participant(
    app: AppHandle,
    user_id: String,
    reason: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let reason = RemoveReason::from_code(&reason)
            .ok_or_else(|| "Choose a reason for the removal.".to_string())?;
        remove_event(&db, &event.id, &user_id, reason, now_secs()).map_err(
            |error| match error {
                EngineError::ParticipantNotInEvent(_) => {
                    "This person has already left or was removed.".to_string()
                }
                other => other.to_string(),
            },
        )?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        people_data(&db)
    })
    .await
}

/// One entry of the block lists (D-110).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockDto {
    user_id: String,
    display_name: String,
    /// The event the block covers. `None`: every event of this host.
    event_id: Option<String>,
    /// The name of that event, for the list.
    event_name: Option<String>,
    note: String,
    created_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockListDto {
    entries: Vec<BlockDto>,
}

/// The block lists, the newest first (D-110).
pub(crate) fn block_list(db: &Db) -> Result<BlockListDto, String> {
    let blocks = swap_db::BlockRepo::list(db.conn()).map_err(|error| error.to_string())?;
    let mut entries = Vec::with_capacity(blocks.len());
    for block in blocks {
        let event_name = match &block.event_id {
            Some(event_id) => EventRepo::get(db.conn(), event_id)
                .map_err(|error| error.to_string())?
                .map(|event| event.name),
            None => None,
        };
        entries.push(BlockDto {
            user_id: block.user_id,
            display_name: block.display_name,
            event_id: block.event_id,
            event_name,
            note: block.note,
            created_at: block.created_at,
        });
    }
    Ok(BlockListDto { entries })
}

/// What the host asks for in a block or a ban (D-110). `account` is a user ID
/// from the member list, a pasted ID, a mention, or a profile link.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockRequestDto {
    account: String,
    display_name: String,
    every_event: bool,
    hide_credit: bool,
    #[serde(default)]
    note: String,
}

/// Block a person, or ban a participant of the current event (D-110). One
/// path for the Settings dialog, the Participants row, and the e2e bridge.
pub(crate) fn block_person(db: &Db, request: &BlockRequestDto) -> Result<BlockListDto, String> {
    let user_id = swap_engine::blocks::parse_discord_user(&request.account).ok_or_else(|| {
        "Paste a Discord user ID, a mention, or a profile link. An ID has 17 to 20 digits."
            .to_string()
    })?;
    let event = current_event(db)?;
    swap_engine::blocks::block(
        db,
        &swap_engine::blocks::BlockRequest {
            event_id: event.as_ref().map(|event| event.id.as_str()),
            user_id: &user_id,
            display_name: if request.display_name.trim().is_empty() {
                &user_id
            } else {
                &request.display_name
            },
            every_event: request.every_event,
            hide_credit: request.hide_credit,
            note: &request.note,
        },
        now_secs(),
    )
    .map_err(action_error)?;
    block_list(db)
}

/// Lift one block (D-110). `event_id` is the scope of the entry: `None` for
/// the block for every event.
pub(crate) fn unblock_person(
    db: &Db,
    user_id: &str,
    event_id: Option<&str>,
) -> Result<BlockListDto, String> {
    let current = current_event(db)?;
    swap_engine::blocks::unblock(
        db,
        event_id,
        current.as_ref().map(|event| event.id.as_str()),
        user_id,
        now_secs(),
    )
    .map_err(action_error)?;
    block_list(db)
}

#[tauri::command]
pub async fn host_list_blocks(app: AppHandle) -> Result<BlockListDto, String> {
    crate::off_main_thread(move || block_list(&open_db_read(&app)?)).await
}

#[tauri::command]
pub async fn host_block_person(
    app: AppHandle,
    request: BlockRequestDto,
) -> Result<BlockListDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let list = block_person(&db, &request)?;
        // A ban queued the removal message and may have freed a turn.
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(list)
    })
    .await
}

#[tauri::command]
pub async fn host_unblock_person(
    app: AppHandle,
    user_id: String,
    event_id: Option<String>,
) -> Result<BlockListDto, String> {
    crate::off_main_thread(move || unblock_person(&open_db(&app)?, &user_id, event_id.as_deref()))
        .await
}

/// D-058, MSW-116: link a second account of the same person. Both accounts are
/// in the roster, so the host picks both and types no id.
#[tauri::command]
pub async fn host_link_accounts(
    app: AppHandle,
    participant_id: String,
    linked_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        link_accounts(&db, &event.id, &participant_id, &linked_id, now_secs())
            .map_err(link_error)?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        people_data(&db)
    })
    .await
}

/// D-058, MSW-116: unlink the second account. The seen ledger is untouched, so
/// the two accounts fall back to their own sets.
#[tauri::command]
pub async fn host_unlink_accounts(
    app: AppHandle,
    user_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        unlink_accounts(&db, &event.id, &user_id, now_secs()).map_err(link_error)?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        people_data(&db)
    })
    .await
}

/// The host copy for a link refusal. It never prints an account id.
fn link_error(error: EngineError) -> String {
    match error {
        EngineError::LinkSameAccount => {
            "That is the same account. Pick the other account of this person.".to_string()
        }
        EngineError::LinkAlreadyLinked(_) => {
            "This person already has a linked account. Unlink it first.".to_string()
        }
        EngineError::LinkAccountBusy(_) => {
            "That account is already linked to someone else. Unlink it first.".to_string()
        }
        EngineError::LinkAccountOut(_) => {
            "That account left or was removed. Pick an account that is still in the event."
                .to_string()
        }
        EngineError::LinkNotFound(_) => "This person has no linked account.".to_string(),
        other => other.to_string(),
    }
}

#[tauri::command]
pub async fn host_add_availability(
    app: AppHandle,
    participant_id: String,
    starts_at: i64,
    ends_at: i64,
    note: Option<String>,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        add_availability(
            &db,
            &event.id,
            &participant_id,
            starts_at,
            ends_at,
            note.as_deref(),
            now_secs(),
        )
        .map_err(|error| error.to_string())?;
        people_data(&db)
    })
    .await
}

#[tauri::command]
pub async fn host_remove_availability(app: AppHandle, id: String) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        remove_availability(&db, &event.id, &id, now_secs()).map_err(|error| error.to_string())?;
        people_data(&db)
    })
    .await
}

#[tauri::command]
pub async fn host_people(app: AppHandle) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        people_data(&db)
    })
    .await
}

fn person_role(role: Role) -> &'static str {
    match role {
        Role::Participant => "Participant",
        Role::FillIn => "Fill-in",
    }
}

fn person_status(membership: Membership, readiness: swap_core::Readiness) -> &'static str {
    match membership {
        Membership::Left => "Left",
        Membership::Removed => "Removed",
        _ if readiness == swap_core::Readiness::Paused => "Paused",
        _ => "Ready",
    }
}

fn people_data(db: &Db) -> Result<PeopleDataDto, String> {
    let Some(event) = current_event(db)? else {
        return Ok(PeopleDataDto {
            event: None,
            rows: Vec::new(),
            counts: RosterCountsDto::default(),
        });
    };
    let tracks =
        TrackRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let participants =
        ParticipantRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let names: std::collections::HashMap<String, String> = participants
        .iter()
        .map(|participant| {
            (
                participant.user_id.clone(),
                participant.display_name.clone(),
            )
        })
        .collect();
    let links: Vec<_> = LinkRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|link| link.unlinked_at.is_none())
        .collect();
    let availability = AvailabilityRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?;
    let restores: std::collections::HashMap<String, i64> =
        RestoreRepo::list_pending(db.conn(), &event.id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .filter(|request| {
                now_secs() <= request.requested_at + swap_engine::RESTORE_REQUEST_SECS
            })
            .map(|request| (request.user_id, request.requested_at))
            .collect();
    let expiry_states =
        ExpiryStateRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let active =
        AssignmentRepo::list_active(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let all_assignments =
        AssignmentRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let overdue: Vec<&str> = active
        .iter()
        .filter(|assignment| assignment.status == AssignmentStatus::Overdue)
        .map(|assignment| assignment.participant_id.as_str())
        .collect();
    let now = now_secs();
    let holders: std::collections::HashSet<&str> = active
        .iter()
        .map(|assignment| assignment.participant_id.as_str())
        .collect();
    let late: std::collections::HashSet<&str> = overdue.iter().copied().collect();
    let counts = swap_engine::counts::roster_counts(&participants, &holders, &late);
    let nudges =
        swap_engine::mid_event::nudge_states(db.conn(), &event.id, now).unwrap_or_default();
    let rows = participants
        .into_iter()
        .map(|participant| {
            let expiry = expiry_states
                .iter()
                .find(|state| state.participant_id == participant.user_id);
            PersonRowDto {
                late: overdue.contains(&participant.user_id.as_str()),
                offer: active
                    .iter()
                    .filter(|assignment| assignment.participant_id == participant.user_id)
                    .filter(|assignment| assignment.status == AssignmentStatus::Offered)
                    .map(|assignment| {
                        let turn = swap_core::anonymity::Participant::of(swap_core::HeldTurn {
                            track_code: assignment.track_code.clone(),
                            round_no: assignment.round + 2,
                            status: assignment.status,
                            due_at: assignment.claim_deadline_at.or(assignment.due_at),
                            late_added_by_host: assignment.late_by_host,
                        });
                        HoldingDto {
                            track_code: turn.track_code.clone(),
                            round_no: turn.round_no,
                            state: assignment_state_label(turn.status).to_string(),
                            due_at: turn.due_at,
                            late_added_by_host: turn.late_added_by_host,
                        }
                    })
                    .next(),
                submitted: all_assignments
                    .iter()
                    .filter(|assignment| assignment.participant_id == participant.user_id)
                    .filter(|assignment| assignment.status == AssignmentStatus::Submitted)
                    // A submitted file can be replaced only while the track
                    // is still in the participant's hands.
                    .filter(|assignment| {
                        tracks.iter().any(|track| {
                            track.code == assignment.track_code
                                && matches!(
                                    track.state,
                                    swap_core::TrackState::InCustody
                                        | swap_core::TrackState::Submitted
                                )
                        })
                    })
                    .max_by_key(|assignment| (assignment.round, assignment.created_at))
                    .map(|assignment| {
                        let turn = swap_core::anonymity::Participant::of(swap_core::HeldTurn {
                            track_code: assignment.track_code.clone(),
                            round_no: assignment.round + 2,
                            status: assignment.status,
                            due_at: assignment.due_at,
                            late_added_by_host: assignment.late_by_host,
                        });
                        HoldingDto {
                            track_code: turn.track_code.clone(),
                            round_no: turn.round_no,
                            state: assignment_state_label(turn.status).to_string(),
                            due_at: turn.due_at,
                            late_added_by_host: turn.late_added_by_host,
                        }
                    }),
                holding: active
                    .iter()
                    .filter(|assignment| assignment.participant_id == participant.user_id)
                    .filter(|assignment| {
                        matches!(
                            assignment.status,
                            AssignmentStatus::Claimed | AssignmentStatus::Overdue
                        )
                    })
                    .max_by_key(|assignment| (assignment.round, assignment.created_at))
                    .map(|assignment| {
                        // The people preview is a participant surface: build it
                        // from a typed, participant-safe turn (MSW-105).
                        let turn = swap_core::anonymity::Participant::of(swap_core::HeldTurn {
                            track_code: assignment.track_code.clone(),
                            round_no: assignment.round + 2,
                            status: assignment.status,
                            due_at: assignment.due_at,
                            late_added_by_host: assignment.late_by_host,
                        });
                        HoldingDto {
                            track_code: turn.track_code.clone(),
                            round_no: turn.round_no,
                            state: assignment_state_label(turn.status).to_string(),
                            due_at: turn.due_at,
                            late_added_by_host: turn.late_added_by_host,
                        }
                    }),
                restore_pending: restores.contains_key(&participant.user_id),
                restore_expires_at: restores
                    .get(&participant.user_id)
                    .map(|requested_at| requested_at + swap_engine::RESTORE_REQUEST_SECS),
                away: availability
                    .iter()
                    .filter(|range| range.participant_id == participant.user_id)
                    .map(|range| AwayDto {
                        id: range.id.clone(),
                        starts_at: range.starts_at,
                        ends_at: range.ends_at,
                        note: range.note.clone(),
                    })
                    .collect(),
                blocked: swap_engine::blocks::is_blocked(
                    db.conn(),
                    &event.id,
                    &participant.user_id,
                )
                .unwrap_or(false),
                id: participant.user_id.clone(),
                display_name: participant.display_name,
                role: person_role(participant.role).to_string(),
                status: person_status(participant.membership, participant.readiness).to_string(),
                seed_track: tracks
                    .iter()
                    .find(|track| track.owner_id == participant.user_id)
                    .map(|track| track.code.clone()),
                timezone: participant.timezone,
                max_handoffs: participant.max_handoffs,
                handoffs_used: SeenRepo::list_for_participant(
                    db.conn(),
                    &event.id,
                    &participant.user_id,
                )
                .map(|seen| seen.len())
                .unwrap_or(0),
                joined_at: participant.created_at,
                delivery_risk: FallbackThreadRepo::exists(
                    db.conn(),
                    &event.id,
                    &participant.user_id,
                )
                .unwrap_or(false),
                expiry_count: expiry.map(|state| state.expiries).unwrap_or(0),
                nudge: nudges
                    .get(&participant.user_id)
                    .map(|state| NudgeDto {
                        allowed: state.allowed,
                        reason: state.reason.map(str::to_string),
                        last_at: state.last_at,
                    })
                    .unwrap_or(NudgeDto {
                        allowed: false,
                        reason: Some("The nudge state is not available.".to_string()),
                        last_at: None,
                    }),
                linked_name: links.iter().find_map(|link| {
                    let other = if link.participant_id == participant.user_id {
                        &link.linked_id
                    } else if link.linked_id == participant.user_id {
                        &link.participant_id
                    } else {
                        return None;
                    };
                    names.get(other.as_str()).cloned()
                }),
            }
        })
        .collect();
    Ok(PeopleDataDto {
        event: Some(summary(db, &event)?),
        rows,
        counts: RosterCountsDto {
            active: counts.active,
            ready: counts.ready,
            paused: counts.paused,
            late: counts.late,
            editing: counts.editing,
            gone: counts.gone,
            fill_ins: counts.fill_ins,
        },
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoHostRowDto {
    user_id: String,
    status: String,
    invited_at: i64,
    expires_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoHostsDto {
    event: Option<EventSummaryDto>,
    rows: Vec<CoHostRowDto>,
}

/// MSW-117: invite one Discord user as a co-host. The invite is one DM with
/// Accept and Decline; it expires in 7 days.
#[tauri::command]
pub async fn host_invite_cohost(app: AppHandle, user_id: String) -> Result<CoHostsDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        swap_engine::invite_cohost(&db, &event.id, &user_id, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        cohosts_data(&db)
    })
    .await
}

/// MSW-117: revoke one co-host. The next execute re-checks the role.
#[tauri::command]
pub async fn host_revoke_cohost(app: AppHandle, user_id: String) -> Result<CoHostsDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        swap_engine::revoke_cohost(&db, &event.id, &user_id, now_secs())
            .map_err(|error| error.to_string())?;
        cohosts_data(&db)
    })
    .await
}

/// MSW-117: the co-host rows for the host screen.
#[tauri::command]
pub async fn host_cohosts(app: AppHandle) -> Result<CoHostsDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        cohosts_data(&db)
    })
    .await
}

fn cohosts_data(db: &Db) -> Result<CoHostsDto, String> {
    let event = current_event(db)?;
    let Some(event) = event else {
        return Ok(CoHostsDto {
            event: None,
            rows: Vec::new(),
        });
    };
    let rows = swap_engine::list_cohosts(db, &event.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|row| CoHostRowDto {
            user_id: row.user_id,
            status: row.status,
            invited_at: row.invited_at,
            expires_at: row.expires_at,
        })
        .collect();
    Ok(CoHostsDto {
        event: Some(summary(db, &event)?),
        rows,
    })
}

/// MSW-246: one nudge for the turn the person holds now.
#[tauri::command]
pub async fn host_nudge_person(
    app: AppHandle,
    user_id: String,
) -> Result<swap_engine::NudgeOutcome, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let outcome = swap_engine::nudge(&db, &event.id, &user_id, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(outcome)
    })
    .await
}

/// MSW-246: one action for every person who needs a nudge now.
#[tauri::command]
pub async fn host_nudge_needing(app: AppHandle) -> Result<usize, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let sent = swap_engine::nudge_needing(&db, &event.id, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(sent)
    })
    .await
}

/// MSW-246: check the plan before the host confirms a new person.
#[tauri::command]
pub async fn host_check_add_person(
    app: AppHandle,
    user_id: String,
    display_name: String,
) -> Result<AddPersonCheckDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let timezone = read_settings(&app)
            .map(|settings| settings.timezone)
            .unwrap_or_else(|_| "UTC".to_string());
        add_person_check(&db, &user_id, &display_name, &timezone, now_secs())
    })
    .await
}

/// MSW-246: add a person for the rounds that have not opened yet.
#[tauri::command]
pub async fn host_add_person(
    app: AppHandle,
    user_id: String,
    display_name: String,
    seed_path: Option<String>,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let timezone: EventSettings =
            serde_json::from_str(&event.settings_json).unwrap_or_default();
        let timezone = timezone
            .host_timezone
            .clone()
            .unwrap_or_else(|| "UTC".to_string());
        let check = add_person_check(&db, &user_id, &display_name, &timezone, now_secs())?;
        if !check.allowed {
            return Err(check
                .reason
                .unwrap_or_else(|| "The person cannot join now.".to_string()));
        }
        let queue_prestart = serde_json::from_str::<EventSettings>(&event.settings_json)
            .unwrap_or_default()
            .mode
            == Mode::Queue
            && event.state == EventState::ScheduleReview;
        if queue_prestart && seed_path.is_none() {
            return Err(
                "A queue event needs a seed file before the queue starts. Choose the seed file."
                    .to_string(),
            );
        }
        match seed_path {
            Some(path) => {
                let settings: EventSettings =
                    serde_json::from_str(&event.settings_json).unwrap_or_default();
                let seed_allowed = match event.state {
                    EventState::Draft | EventState::Signup => true,
                    EventState::ScheduleReview => settings.mode == Mode::Queue,
                    _ => false,
                };
                if !seed_allowed {
                    return Err(
                        "A new seed needs Round 1 or joining to reopen. Add this person without a seed as a fill-in."
                            .to_string(),
                    );
                }
                let bytes = fs::read(&path)
                    .map_err(|_| "That seed file cannot be read. Choose it again.".to_string())?;
                let filename = Path::new(&path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| "That seed file name cannot be used.".to_string())?;
                let store = open_store(&app)?;
                let preparer = app.state::<crate::audio::AudioSupport>().preparer();
                swap_engine::add_seeded_person_as(
                    &db,
                    &store,
                    &preparer,
                    &swap_engine::JoinRequest {
                        event_id: &event.id,
                        user_id: &user_id,
                        display_name: &check.name,
                        timezone: &timezone,
                        max_handoffs: swap_engine::preferences::maximum_tracks(&settings),
                        filename,
                        bytes: &bytes,
                    },
                    now_secs(),
                )
                .map_err(|error| error.to_string())?;
            }
            None => add_person(&db, &user_id, &check.name, &timezone, now_secs())?,
        }
        people_data(&db)
    })
    .await
}

/// The total rounds as people see them: R1 is the seed round.
fn total_rounds(db: &Db, event: &EventRecord) -> Result<u32, String> {
    let tracks =
        TrackRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    let exchange = swap_engine::counts::exchange_rounds(
        PlanRepo::latest(db.conn(), &event.id)
            .map_err(|error| error.to_string())?
            .map(|plan| plan.rounds),
        tracks.len(),
        settings.rounds,
    );
    Ok(exchange + 1)
}

/// The round that is open now, as people see it. 0 means no round has opened.
fn shown_round(db: &Db, event: &EventRecord) -> Result<u32, String> {
    let seed_round = RoundRepo::get(db.conn(), &event.id, 1).map_err(|error| error.to_string())?;
    if seed_round.is_some_and(|round| round.status == RoundStatus::Open) {
        return Ok(1);
    }
    let current_exchange = current_exchange_index(db, &event.id)?;
    Ok(if current_exchange > 0 {
        current_exchange + 1
    } else {
        0
    })
}

fn add_person_check(
    db: &Db,
    user_id: &str,
    display_name: &str,
    _timezone: &str,
    _now: i64,
) -> Result<AddPersonCheckDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let name = display_name.trim().to_string();
    let paused_signup = event.state == EventState::Paused
        && RoundRepo::get(db.conn(), &event.id, 1)
            .map_err(|error| error.to_string())?
            .is_some_and(|round| round.status == RoundStatus::Open);
    let (_role, _membership, fill_in) = match event.state {
        EventState::Draft | EventState::Signup => (Role::Participant, Membership::SignedUp, false),
        EventState::Paused if paused_signup => (Role::Participant, Membership::SignedUp, false),
        EventState::ScheduleReview | EventState::Active | EventState::Paused => {
            (Role::FillIn, Membership::Active, true)
        }
        EventState::Reveal | EventState::Archived => {
            return Ok(AddPersonCheckDto {
                allowed: false,
                name,
                start_round: 0,
                fill_in: false,
                reason: Some("The event is revealed. The participants are fixed.".to_string()),
            });
        }
    };
    let refuse = |start_round: u32, reason: String| AddPersonCheckDto {
        allowed: false,
        name: name.clone(),
        start_round,
        fill_in,
        reason: Some(reason),
    };
    if let Some(existing) =
        ParticipantRepo::get(db.conn(), &event.id, user_id).map_err(|error| error.to_string())?
    {
        return Ok(refuse(
            0,
            match existing.membership {
                Membership::Left => format!("{name} left this event. Use Restore on their row."),
                Membership::Removed => format!("{name} was removed from this event."),
                _ => format!("{name} is already in this event."),
            },
        ));
    }
    if swap_engine::blocks::is_blocked(db.conn(), &event.id, user_id)
        .map_err(|error| error.to_string())?
    {
        return Ok(refuse(
            0,
            format!("{name} is on the block list. Unblock them in Settings first."),
        ));
    }
    if let Some(other) =
        EventRepo::open_for_user(db.conn(), user_id).map_err(|error| error.to_string())?
        && other.id != event.id
    {
        return Ok(refuse(
            0,
            format!(
                "{name} is already in another open event ({}). Finish or remove that membership first.",
                other.name
            ),
        ));
    }
    let current = shown_round(db, &event)?;
    let start = if fill_in { current.max(2) } else { 2 };
    Ok(AddPersonCheckDto {
        allowed: true,
        name,
        start_round: start,
        fill_in,
        reason: None,
    })
}

fn add_person(
    db: &Db,
    user_id: &str,
    display_name: &str,
    timezone: &str,
    now: i64,
) -> Result<(), String> {
    let check = add_person_check(db, user_id, display_name, timezone, now)?;
    if !check.allowed {
        return Err(check
            .reason
            .unwrap_or_else(|| "The person cannot join now.".to_string()));
    }
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    let role = if check.fill_in {
        Role::FillIn
    } else {
        Role::Participant
    };
    let paused_signup = event.state == EventState::Paused
        && RoundRepo::get(db.conn(), &event.id, 1)
            .map_err(|error| error.to_string())?
            .is_some_and(|round| round.status == RoundStatus::Open);
    let membership =
        if matches!(event.state, EventState::Draft | EventState::Signup) || paused_signup {
            Membership::SignedUp
        } else {
            Membership::Active
        };
    let transaction = db
        .conn()
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    ParticipantRepo::upsert(
        &transaction,
        &swap_db::ParticipantRecord {
            event_id: event.id.clone(),
            user_id: user_id.to_string(),
            display_name: check.name.clone(),
            role,
            membership,
            readiness: swap_core::Readiness::Ready,
            // The app never asks for a timezone that it cannot know. The host
            // timezone applies.
            timezone: timezone.to_string(),
            max_handoffs: swap_engine::preferences::maximum_tracks(&settings),
            created_at: now,
            updated_at: now,
        },
    )
    .map_err(|error| error.to_string())?;
    AuditRepo::insert(
        &transaction,
        &event.id,
        now,
        "Host",
        "Participant added",
        Some(&check.name),
        &serde_json::json!({
            "userId": user_id,
            "role": if check.fill_in { "Fill-in" } else { "Participant" },
            "phase": format!("{:?}", event.state),
            "seed": false,
            "onBehalf": true,
        })
        .to_string(),
    )
    .map_err(|error| error.to_string())?;
    if check.fill_in {
        swap_engine::mid_event::welcome_fill_in(&transaction, &event.id, user_id, now)
            .map_err(|error| error.to_string())?;
    } else {
        swap_engine::mid_event::welcome_signed_up(&transaction, &event.id, user_id, now)
            .map_err(|error| error.to_string())?;
    }
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn host_plan(app: AppHandle) -> Result<PlanDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        plan_data(&db)
    })
    .await
}

fn plan_data(db: &Db) -> Result<PlanDataDto, String> {
    let Some(event) = current_event(db)? else {
        return Ok(PlanDataDto {
            status: "No event".to_string(),
            event: None,
            version: 0,
            exchange_rounds: 0,
            total_rounds: 0,
            gaps: 0,
            handoff_policy: "Strict".to_string(),
            open_schedule: false,
            tracks: 0,
            participants: 0,
            committed: false,
            matrix: Vec::new(),
            seed_owners: Vec::new(),
            graph: GraphDto {
                round: 0,
                edges: Vec::new(),
            },
            groups: Vec::new(),
            phases: Vec::new(),
            warnings: Vec::new(),
            lock_check: None,
        });
    };
    let summary = summary(db, &event)?;
    let event_settings: EventSettings =
        serde_json::from_str(&event.settings_json).unwrap_or_default();
    let Some(plan) = PlanRepo::latest(db.conn(), &event.id).map_err(|error| error.to_string())?
    else {
        return Ok(PlanDataDto {
            status: "No plan".to_string(),
            event: Some(summary),
            version: 0,
            exchange_rounds: event_rounds(db, &event)?,
            total_rounds: total_rounds(db, &event)?,
            gaps: 0,
            handoff_policy: event_settings
                .handoff_policy
                .clone()
                .unwrap_or_else(|| "Strict".to_string()),
            open_schedule: event_settings.schedule_visibility.as_deref() == Some("Open"),
            tracks: TrackRepo::list_for_event(db.conn(), &event.id)
                .map_err(|error| error.to_string())?
                .len(),
            participants: active_seeders(
                &ParticipantRepo::list_for_event(db.conn(), &event.id)
                    .map_err(|error| error.to_string())?,
            ),
            committed: false,
            matrix: Vec::new(),
            seed_owners: Vec::new(),
            graph: GraphDto {
                round: 0,
                edges: Vec::new(),
            },
            groups: Vec::new(),
            phases: Vec::new(),
            warnings: Vec::new(),
            lock_check: None,
        });
    };
    let assignments = PlanRepo::list_assignments(db.conn(), &event.id, plan.version)
        .map_err(|error| error.to_string())?;
    let participants =
        ParticipantRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let name_for = |user_id: &str| {
        participants
            .iter()
            .find(|participant| participant.user_id == user_id)
            .map(|participant| participant.display_name.clone())
            .unwrap_or_else(|| user_id.to_string())
    };
    let tracks =
        TrackRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let settings: EventSettings = if plan.settings_json.trim() == "{}" {
        serde_json::from_str(&event.settings_json).unwrap_or_default()
    } else {
        serde_json::from_str(&plan.settings_json).unwrap_or_default()
    };
    let (groups, group_of) = planner_groups(&settings, &participants, &tracks);
    let mut warnings = planner_group_warnings(&settings, &participants, plan.rounds);
    let phases = planner_phases(&settings, &assignments, &tracks, &group_of, plan.rounds);
    let fallback: Vec<u32> = phases
        .iter()
        .filter(|phase| phase.global_pool)
        .map(|phase| phase.index + 1)
        .collect();
    if let (Some(first), Some(last)) = (fallback.first(), fallback.last()) {
        let label = if first == last {
            format!("Phase {first}")
        } else {
            format!("Phases {first}–{last}")
        };
        let detail = if first == last {
            "The plan could not fill this phase inside the seed groups. It uses tracks from every group. No person gets the same track twice.".to_string()
        } else {
            "The plan could not fill these phases inside the seed groups. It uses tracks from every group. No person gets the same track twice.".to_string()
        };
        warnings.push(PlannerWarningDto {
            id: "group-fallback".to_string(),
            severity: "warn".to_string(),
            title: format!("{label} used tracks from every group"),
            detail,
        });
    }
    let group_for = |owner_id: &str| {
        group_of
            .get(owner_id)
            .cloned()
            .unwrap_or_else(|| "—".to_string())
    };
    let live_assignments =
        AssignmentRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let open_round = matches!(event.state, EventState::Active | EventState::Paused)
        && RoundRepo::get(db.conn(), &event.id, summary.round)
            .ok()
            .flatten()
            .is_some_and(|round| round.status == RoundStatus::Open && round.deadline_at.is_some());
    let matrix = tracks
        .iter()
        .map(|track| MatrixTrackDto {
            track_code: track.code.clone(),
            owner_id: track.owner_id.clone(),
            owner_group: group_for(&track.owner_id),
            cells: (0..plan.rounds)
                .map(|round| {
                    let planned = assignments
                        .iter()
                        .find(|assignment| {
                            assignment.round == round && assignment.track_code == track.code
                        })
                        .map(|assignment| assignment.participant_id.as_str())
                        .unwrap_or("");
                    let latest_holder = live_assignments
                        .iter()
                        .filter(|assignment| {
                            assignment.round == round
                                && assignment.track_code == track.code
                                && assignment.participant_id == planned
                        })
                        .max_by_key(|assignment| (assignment.offered_at, assignment.created_at));
                    let assignment_state = latest_holder
                        .map(|assignment| assignment_state_label(assignment.status).to_string());
                    // Only the open round can take a fill-in now. The engine
                    // owns the stranded and active-holder gates.
                    let available = open_round
                        && round + 2 == summary.round
                        && fill_in_available(db, &event.id, &track.code, round + 2)
                            .unwrap_or(false);
                    PlanCellDto {
                        round,
                        track_code: track.code.clone(),
                        participant_id: planned.to_string(),
                        participant_name: name_for(planned),
                        assignment_state,
                        fill_in_available: available,
                    }
                })
                .collect(),
        })
        .collect();
    // The graph shows the round that is open now, or the first exchange round
    // before the event starts. A host in Round 3 saw "Round 2 graph" before.
    let graph_round = summary
        .round
        .checked_sub(2)
        .filter(|round| *round < plan.rounds)
        .unwrap_or(0);
    let edges = assignments
        .iter()
        .filter(|assignment| assignment.round == graph_round)
        .map(|assignment| GraphEdgeDto {
            track_code: assignment.track_code.clone(),
            participant_name: name_for(&assignment.participant_id),
        })
        .collect();
    let committed = matches!(
        event.state,
        EventState::Active | EventState::Paused | EventState::Reveal | EventState::Archived
    );
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    let seed_owners = tracks
        .iter()
        .map(|track| SeedOwnerDto {
            track_code: track.code.clone(),
            owner_id: track.owner_id.clone(),
            owner_name: participants
                .iter()
                .find(|participant| participant.user_id == track.owner_id)
                .map(|participant| participant.display_name.clone())
                .unwrap_or_else(|| track.owner_id.clone()),
        })
        .collect();
    Ok(PlanDataDto {
        status: if committed { "Committed" } else { "Draft" }.to_string(),
        event: Some(summary),
        version: plan.version,
        exchange_rounds: plan.rounds,
        total_rounds: swap_engine::counts::total_rounds(
            Some(plan.rounds),
            true,
            tracks.len(),
            event_settings.rounds,
        ),
        gaps: plan_gaps(plan.rounds, tracks.len(), assignments.len()),
        handoff_policy: settings
            .handoff_policy
            .clone()
            .unwrap_or_else(|| "Strict".to_string()),
        open_schedule: settings.schedule_visibility.as_deref() == Some("Open"),
        tracks: tracks.len(),
        participants: active_seeders(&participants),
        committed,
        matrix,
        seed_owners,
        graph: GraphDto {
            round: graph_round,
            edges,
        },
        groups,
        phases,
        warnings,
        lock_check: if committed {
            None
        } else {
            swap_engine::plan_lock_check(db, &event.id)
                .map_err(|error| error.to_string())?
                .map(PlanBlockDto::from)
        },
    })
}

/// A deterministic planning heuristic for the host. It estimates coverage,
/// reach, balance, and variety. It does not predict edits or quality.
fn planner_groups(
    settings: &EventSettings,
    participants: &[swap_db::ParticipantRecord],
    tracks: &[swap_db::TrackRecord],
) -> (
    Vec<PlannerGroupDto>,
    std::collections::BTreeMap<String, String>,
) {
    let count = settings.group_count.unwrap_or(1) as usize;
    if settings.mode != Mode::Classic || count <= 1 {
        return (Vec::new(), std::collections::BTreeMap::new());
    }
    let mut active: Vec<&swap_db::ParticipantRecord> = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active
                && participant.role == Role::Participant
                && participant.readiness == swap_core::Readiness::Ready
        })
        .collect();
    active.sort_by(|left, right| {
        left.display_name
            .cmp(&right.display_name)
            .then_with(|| left.user_id.cmp(&right.user_id))
    });
    if active.is_empty() {
        return (Vec::new(), std::collections::BTreeMap::new());
    }
    let count = count.min(active.len());
    let sizes =
        swap_core::group_sizes(active.len(), count as u32, settings.group_size.unwrap_or(0));
    if sizes.len() <= 1 {
        return (Vec::new(), std::collections::BTreeMap::new());
    }
    let mut groups = Vec::new();
    let mut group_of = std::collections::BTreeMap::new();
    let mut start = 0;
    for (index, group_size) in sizes.iter().enumerate() {
        let end = start + *group_size as usize;
        let members = &active[start..end];
        start = end;
        let name = group_name(index);
        let mut track_codes: Vec<String> = tracks
            .iter()
            .filter(|track| {
                members
                    .iter()
                    .any(|participant| participant.user_id == track.owner_id)
            })
            .map(|track| track.code.clone())
            .collect();
        track_codes.sort();
        let owned = track_codes.len();
        for participant in members {
            group_of.insert(participant.user_id.clone(), name.clone());
        }
        groups.push(PlannerGroupDto {
            name,
            size: members.len(),
            tracks: owned,
            track_codes,
            participants: members
                .iter()
                .map(|participant| participant.display_name.clone())
                .collect(),
        });
    }
    (groups, group_of)
}

/// Empty cells in the plan: every exchange round has one cell per track.
fn plan_gaps(rounds: u32, tracks: usize, assignments: usize) -> u32 {
    swap_engine::counts::plan_gaps(rounds, tracks, assignments)
}

/// Active participants who own a seed. Fill-ins and leavers do not count.
fn active_seeders(participants: &[swap_db::ParticipantRecord]) -> usize {
    participants
        .iter()
        .filter(|participant| {
            participant.role == Role::Participant
                && matches!(
                    participant.membership,
                    Membership::Seeded | Membership::Active
                )
        })
        .count()
}

fn group_name(index: usize) -> String {
    char::from(b'A' + (index % 26) as u8).to_string()
}

fn planner_group_warnings(
    settings: &EventSettings,
    participants: &[swap_db::ParticipantRecord],
    rounds: u32,
) -> Vec<PlannerWarningDto> {
    if settings.mode != Mode::Classic
        || matches!(settings.group_mode.as_deref(), Some("Single group"))
    {
        return Vec::new();
    }
    let active = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active
                && participant.role == Role::Participant
                && participant.readiness == swap_core::Readiness::Ready
        })
        .count();
    if active == 0 {
        return Vec::new();
    }
    let count = settings
        .group_count
        .unwrap_or(1)
        .clamp(1, swap_core::MAX_GROUP_COUNT);
    let size = settings.group_size.unwrap_or(0);
    let sizes = swap_core::group_sizes(active, count, size);
    // D-118: groups swap every K rounds only.
    swap_core::group_warnings(&sizes, rounds)
        .into_iter()
        .map(|warning| match warning {
            swap_core::GroupWarning::Small { size } => PlannerWarningDto {
                id: "group-size-small".to_string(),
                severity: "info".to_string(),
                title: "Group size is below the soft minimum".to_string(),
                detail: format!(
                    "The smallest group has {size} people. The soft minimum is 5. The host can continue."
                ),
            },
            swap_core::GroupWarning::Large { size } => PlannerWarningDto {
                id: "group-size-large".to_string(),
                severity: "info".to_string(),
                title: "Group size is above the soft maximum".to_string(),
                detail: format!(
                    "The largest group has {size} people. The soft maximum is 12. The host can continue."
                ),
            },
            swap_core::GroupWarning::Unequal { smallest, largest } => PlannerWarningDto {
                id: "group-size-unequal".to_string(),
                severity: "info".to_string(),
                title: "Groups are unequal".to_string(),
                detail: format!("The groups have {smallest} and {largest} people."),
            },
            swap_core::GroupWarning::Cadence { phases } => PlannerWarningDto {
                id: "group-cadence".to_string(),
                severity: "info".to_string(),
                title: "The swap cadence is outside the target".to_string(),
                detail: format!(
                    "The default cadence gives {phases} phases. The target is 3 to 5 phases. The host can continue."
                ),
            },
        })
        .collect()
}

fn planner_phases(
    settings: &EventSettings,
    assignments: &[swap_db::PlanAssignmentRecord],
    tracks: &[swap_db::TrackRecord],
    group_of: &std::collections::BTreeMap<String, String>,
    rounds: u32,
) -> Vec<PlannerPhaseDto> {
    if settings.mode != Mode::Classic || rounds == 0 {
        return Vec::new();
    }
    let mut sizes: std::collections::BTreeMap<&str, u32> = std::collections::BTreeMap::new();
    for group in group_of.values() {
        *sizes.entry(group.as_str()).or_default() += 1;
    }
    let group_count = sizes.len();
    if group_count <= 1 {
        return Vec::new();
    }
    let largest = sizes.values().copied().max().unwrap_or(1);
    let _ = largest;
    // D-118: groups swap every K rounds only.
    let cadence = swap_core::default_cadence(rounds);
    if cadence == 0 {
        return Vec::new();
    }
    let group_index = |name: &str| -> Option<usize> {
        name.as_bytes().first().map(|byte| (byte - b'A') as usize)
    };
    let owners: std::collections::BTreeMap<&str, &str> = tracks
        .iter()
        .map(|track| (track.code.as_str(), track.owner_id.as_str()))
        .collect();
    let phase_count = rounds.div_ceil(cadence);
    (0..phase_count)
        .map(|phase| {
            let start_round = phase * cadence;
            let phase_rounds = cadence.min(rounds - start_round);
            let mut global_pool = false;
            for assignment in assignments.iter().filter(|assignment| {
                assignment.round >= start_round && assignment.round < start_round + phase_rounds
            }) {
                let Some(person_group) = group_of
                    .get(&assignment.participant_id)
                    .and_then(|name| group_index(name))
                else {
                    continue;
                };
                let Some(owner) = owners.get(assignment.track_code.as_str()) else {
                    continue;
                };
                let Some(track_group) = group_of.get(*owner).and_then(|name| group_index(name))
                else {
                    continue;
                };
                let expected =
                    (track_group + group_count - (phase as usize % group_count)) % group_count;
                if person_group != expected {
                    global_pool = true;
                    break;
                }
            }
            PlannerPhaseDto {
                index: phase,
                start_round,
                rounds: phase_rounds,
                global_pool,
            }
        })
        .collect()
}

fn event_rounds(db: &Db, event: &EventRecord) -> Result<u32, String> {
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    if let Some(plan) = PlanRepo::latest(db.conn(), &event.id).map_err(|error| error.to_string())? {
        return Ok(plan.rounds);
    }
    let seeds = TrackRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .len() as u32;
    Ok(live_exchange_rounds(seeds, settings.rounds))
}

/// The live exchange length before a plan exists. N seeds allow at most
/// N - 1 exchange rounds (no repeat, no own track). A host cap above that is
/// not a plan; the UI warns about it from `exchange_cap`.
fn live_exchange_rounds(seeds: u32, cap: Option<u32>) -> u32 {
    swap_engine::counts::exchange_rounds(None, seeds as usize, cap)
}

#[tauri::command]
pub async fn host_create_event(
    app: AppHandle,
    draft: EventDraftDto,
) -> Result<EventSummaryDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        create_host_event(&db, draft)
    })
    .await
}

fn create_host_event(db: &Db, draft: EventDraftDto) -> Result<EventSummaryDto, String> {
    create_host_event_with_secret(db, draft, None)
}

/// Create the host event. Tests and the UI fixture generator pass a fixed
/// secret so that track codes and the plan are reproducible.
fn create_host_event_with_secret(
    db: &Db,
    draft: EventDraftDto,
    secret_hex: Option<&str>,
) -> Result<EventSummaryDto, String> {
    if draft.name.trim().is_empty() {
        return Err("the event name is empty".to_string());
    }
    let settings = settings_from_draft(&draft, &EventSettings::default());
    settings.validate().map_err(|error| error.to_string())?;
    let now = now_secs();
    let id = format!("evt-{}", now_nanos());
    // The event, its audit entry, and the current-event mark commit together
    // (MSW-147).
    let transaction = db
        .conn()
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    create_event_in(
        &transaction,
        &id,
        &draft.name,
        now as u64,
        &settings,
        secret_hex,
        now,
    )
    .map_err(action_error)?;
    AuditRepo::insert(
        &transaction,
        &id,
        now,
        "Host",
        "Event created",
        Some(&draft.name),
        &serde_json::to_string(&settings).unwrap_or_else(|_| "{}".to_string()),
    )
    .map_err(|_| ACTION_NOT_RECORDED.to_string())?;
    MetaRepo::set(&transaction, "host.current_event", &id)
        .map_err(|_| ACTION_NOT_RECORDED.to_string())?;
    transaction
        .commit()
        .map_err(|_| ACTION_NOT_RECORDED.to_string())?;
    let event = EventRepo::get(db.conn(), &id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "the event was not stored".to_string())?;
    summary(db, &event)
}

#[tauri::command]
pub async fn host_generate_plan(app: AppHandle) -> Result<PlanDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        generate_host_plan(&db)
    })
    .await
}

/// The result of deleting the current event (MSW-152).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventDeleteDto {
    event_name: String,
    files_removed: usize,
    /// A local copy that the delete could not clear. The event data is gone.
    warning: Option<String>,
}

fn event_delete_error(error: EventDeleteError) -> String {
    match error {
        EventDeleteError::NotFound => {
            "MSW-EVENT-004: There is no event to delete.".to_string()
        }
        EventDeleteError::JoiningOpen => {
            "MSW-EVENT-001: People can still join the event. Close joining, then delete the event."
                .to_string()
        }
        EventDeleteError::OpenRound => {
            "MSW-EVENT-002: The event has an open round. Finish the round, then delete the event."
                .to_string()
        }
        EventDeleteError::LiveOffer => {
            "MSW-EVENT-003: The event has a live offer. Finish the round, then delete the event."
                .to_string()
        }
        EventDeleteError::Db(_) => {
            "MSW-EVENT-005: The app could not delete the event. The app did not change the event data. Choose Delete event data again."
                .to_string()
        }
    }
}

/// Remove the blobs and previews that no other event references. Returns the
/// number of blobs removed and whether any file stayed behind.
fn remove_event_files(data: &Path, hashes: &[String]) -> (usize, bool) {
    let store = swap_files::BlobStore::new(data.join("files"));
    let mut files_removed = 0;
    let mut warning = false;
    for hash in hashes {
        match store.remove(hash) {
            Ok(true) => files_removed += 1,
            Ok(false) => {}
            Err(_) => warning = true,
        }
        let preview = data.join("previews").join(format!("{hash}.wav"));
        if let Err(error) = fs::remove_file(&preview)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            warning = true;
        }
    }
    (files_removed, warning)
}

/// Delete the current event from this computer. The database rows go first,
/// inside one transaction. Then the app removes the blobs that no other event
/// uses, their previews, and the app's own recovery copies. The backup folder
/// that the host selected is an export and stays unchanged.
#[tauri::command]
pub async fn host_delete_event(app: AppHandle) -> Result<EventDeleteDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| event_delete_error(EventDeleteError::NotFound))?;
        let report = delete_event(&db, &event.id, now_secs()).map_err(event_delete_error)?;
        let data = data_directory(&app)?;

        let (files_removed, mut warning) =
            remove_event_files(&data, &report.removable_blobs);
        if swap_db::backup::delete_event_from_recovery_copies(&data, &report.event_id).is_err() {
            warning = true;
        }
        if swap_db::backup::remove_staged_restore(&data, "monsquaz.db").is_err() {
            warning = true;
        }

        Ok(EventDeleteDto {
            event_name: report.event_name,
            files_removed,
            warning: warning.then(|| {
                "The event is deleted. The app could not clear one local copy. Check that this computer has free space, then restart the app."
                    .to_string()
            }),
        })
    })
    .await
}

#[tauri::command]
pub async fn host_handover_sheet(app: AppHandle) -> Result<swap_engine::HandoverSheet, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        handover_sheet(&db, &event.id, now_secs()).map_err(|error| error.to_string())
    })
    .await
}

/// Save the sheet through the path that the save dialog returned.
#[tauri::command]
pub async fn host_export_handover(
    app: AppHandle,
    path: String,
    format: String,
) -> Result<(), String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let sheet =
            handover_sheet(&db, &event.id, now_secs()).map_err(|error| error.to_string())?;
        let text = match format.as_str() {
            "csv" => crate::handover_export::handover_csv(&sheet),
            "html" => {
                let timezone = read_settings(&app)
                    .map(|settings| settings.timezone)
                    .unwrap_or_else(|_| "UTC".to_string());
                crate::handover_export::handover_html(&sheet, &timezone)
            }
            other => return Err(format!("unknown handover format: {other}")),
        };
        fs::write(&path, text).map_err(|error| error.to_string())
    })
    .await
}

/// MSW-125/126: what each download button can do now, and why not.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportReadinessDto {
    reveal_zip: Option<String>,
    runbook: Option<String>,
    keepsakes: Option<String>,
}

/// Read the blocker for each album export. The UI disables the button and
/// repeats the sentence, so a disabled control always names its reason.
#[tauri::command]
pub async fn host_export_readiness(app: AppHandle) -> Result<ExportReadinessDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        export_readiness(&db)
    })
    .await
}

fn export_readiness(db: &Db) -> Result<ExportReadinessDto, String> {
    let Some(event) = current_event(db)? else {
        let reason = Some("There is no event yet.".to_string());
        return Ok(ExportReadinessDto {
            reveal_zip: reason.clone(),
            runbook: reason.clone(),
            keepsakes: reason,
        });
    };
    let plan = PlanRepo::latest(db.conn(), &event.id).map_err(|error| error.to_string())?;
    if plan.is_none() {
        let reason = Some("The schedule is not generated yet.".to_string());
        return Ok(ExportReadinessDto {
            reveal_zip: None,
            runbook: reason.clone(),
            keepsakes: reason,
        });
    }
    // A keepsake batch fails when a submitted track has no final audio. The
    // check mirrors the export: a track whose live files are all empty has no
    // final file. A fully quarantined track is a hole, not a missing file.
    let assignments =
        AssignmentRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let mut missing = std::collections::BTreeSet::new();
    for assignment in assignments
        .iter()
        .filter(|assignment| assignment.status == AssignmentStatus::Submitted)
    {
        if missing.contains(&assignment.track_code) {
            continue;
        }
        let live = FileRepo::list_live_for_track(db.conn(), &event.id, &assignment.track_code)
            .map_err(|error| error.to_string())?;
        let all = FileRepo::list_for_track(db.conn(), &event.id, &assignment.track_code)
            .map_err(|error| error.to_string())?;
        if live.is_empty() && all.is_empty() {
            missing.insert(assignment.track_code.clone());
        }
    }
    let keepsakes = if missing.is_empty() {
        None
    } else {
        Some(format!(
            "The final audio is missing for {}.",
            missing.into_iter().collect::<Vec<_>>().join(", ")
        ))
    };
    Ok(ExportReadinessDto {
        reveal_zip: None,
        runbook: None,
        keepsakes,
    })
}

/// Save the runbook ZIP: one Markdown page and one printable page.
#[tauri::command]
pub async fn host_export_runbook(app: AppHandle, path: String) -> Result<(), String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let now = now_secs();
        let zip =
            swap_engine::runbook_zip(&db, &event.id, now).map_err(|error| error.to_string())?;
        fs::write(&path, zip).map_err(|error| error.to_string())?;
        AuditRepo::insert(
            db.conn(),
            &event.id,
            now,
            "Host",
            "Runbook exported",
            Some(&event.name),
            "{}",
        )
        .map_err(|_| ACTION_NOT_RECORDED.to_string())?;
        Ok(())
    })
    .await
}

/// One person's folder in the keepsake ZIP. The host uses the name to choose
/// the recipient. The ZIP itself holds no name before the reveal.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeepsakeFolderDto {
    folder: String,
    user_id: String,
    display_name: String,
    tracks: Vec<String>,
}

/// Save the keepsake ZIP and return the host-only folder map.
#[tauri::command]
pub async fn host_export_keepsakes(
    app: AppHandle,
    path: String,
) -> Result<Vec<KeepsakeFolderDto>, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let store = open_store(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let now = now_secs();
        let batch = swap_engine::keepsakes(&db, &store, &event.id, now)
            .map_err(|error| error.to_string())?;
        fs::write(&path, batch.zip).map_err(|error| error.to_string())?;
        AuditRepo::insert(
            db.conn(),
            &event.id,
            now,
            "Host",
            "Keepsakes exported",
            Some(&event.name),
            &serde_json::json!({ "folders": batch.folders.len() }).to_string(),
        )
        .map_err(|_| ACTION_NOT_RECORDED.to_string())?;
        Ok(batch
            .folders
            .into_iter()
            .map(|folder| KeepsakeFolderDto {
                folder: folder.folder,
                user_id: folder.user_id,
                display_name: folder.display_name,
                tracks: folder.tracks,
            })
            .collect())
    })
    .await
}

#[tauri::command]
pub async fn host_repair_groups(app: AppHandle) -> Result<PlanDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        repair_host_groups(&db)
    })
    .await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueWaveDto {
    offers: usize,
}

#[tauri::command]
pub async fn host_queue_dispatch(app: AppHandle) -> Result<QueueWaveDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let result = dispatch_host_queue_wave(&db);
        if result.as_ref().is_ok_and(|wave| wave.offers > 0) {
            #[cfg(feature = "live")]
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        result
    })
    .await
}

fn dispatch_host_queue_wave(db: &Db) -> Result<QueueWaveDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let now = now_secs();
    let outcome = dispatch_queue_wave(db, &event.id, now).map_err(|error| error.to_string())?;
    Ok(QueueWaveDto {
        offers: outcome.offers,
    })
}

fn repair_host_groups(db: &Db) -> Result<PlanDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let now = now_secs();
    // The engine writes the plan and the "Groups repaired" audit entry in one
    // transaction.
    repair_group_schedule(db, &event.id, now).map_err(action_error)?;
    plan_data(db)
}

fn generate_host_plan(db: &Db) -> Result<PlanDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let now = now_secs();
    if event.state == EventState::Signup {
        return Err("Close joining before you generate the schedule.".to_string());
    }
    generate_schedule(db, &event.id, now).map_err(|error| match error {
        EngineError::Db(_) => action_error(error),
        other => plan_error_copy(&other),
    })?;
    plan_data(db)
}

/// Host copy for a plan the engine refuses: what is wrong and the next step.
/// Engine messages name internals: the old cap name and the command name.
fn plan_error_copy(error: &EngineError) -> String {
    match error {
        EngineError::InsufficientHandoffs {
            participant,
            allowed,
            required,
        } => format!(
            "{participant}'s claim cap is {allowed}, but full coverage needs {required} editing rounds from everyone. Raise {participant}'s claim cap in Participants, or set Participation to Cap-limited in Event setup."
        ),
        other => other.to_string(),
    }
}

#[tauri::command]
pub async fn host_start_queue_event(app: AppHandle) -> Result<QueueStartDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let started = start_host_queue(&db)?;
        // The first batch queued its offers: the bot sends them now, not at
        // its next tick.
        if started.offers > 0 {
            #[cfg(feature = "live")]
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        Ok(started)
    })
    .await
}

/// Start the queue. The one path for the app and for the e2e bridge, so the
/// two cannot disagree about what the start returns.
pub(crate) fn start_host_queue(db: &Db) -> Result<QueueStartDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let wave = start_queue_event(db, &event.id, now_secs()).map_err(action_error)?;
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    Ok(QueueStartDto {
        event: summary(db, &event)?,
        offers: wave.offers,
    })
}

/// The started queue and its first batch (MSW-279): the start sends that
/// batch, so the host learns how many offers went out.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueStartDto {
    #[serde(flatten)]
    event: EventSummaryDto,
    offers: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FillInCandidateDto {
    participant_id: String,
    display_name: String,
    seen: usize,
    cap: u32,
    /// "volunteer" or "extra_turn" (D-050).
    tier: &'static str,
    edits: usize,
}

impl From<swap_engine::FillInCandidate> for FillInCandidateDto {
    fn from(candidate: swap_engine::FillInCandidate) -> Self {
        Self {
            tier: match candidate.tier {
                swap_engine::FillInTier::Volunteer => "volunteer",
                swap_engine::FillInTier::ExtraTurn => "extra_turn",
            },
            edits: candidate.edits,
            participant_id: candidate.participant_id,
            display_name: candidate.display_name,
            seen: candidate.seen,
            cap: candidate.cap,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FillInIneligibleDto {
    participant_id: String,
    display_name: String,
    seen: usize,
    cap: u32,
    edits: usize,
    reason: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FillInReviewDto {
    candidates: Vec<FillInCandidateDto>,
    ineligible: Vec<FillInIneligibleDto>,
    passable: bool,
}

#[tauri::command]
pub async fn host_fill_in_review(
    app: AppHandle,
    track_code: String,
    round_no: u32,
) -> Result<FillInReviewDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let review = fill_in_review(&db, &event.id, &track_code, round_no, now_secs())
            .map_err(|error| error.to_string())?;
        Ok(FillInReviewDto {
            candidates: review
                .candidates
                .into_iter()
                .map(FillInCandidateDto::from)
                .collect(),
            ineligible: review
                .ineligible
                .into_iter()
                .map(|person| FillInIneligibleDto {
                    participant_id: person.participant_id,
                    display_name: person.display_name,
                    seen: person.seen,
                    cap: person.cap,
                    edits: person.edits,
                    reason: person.reason,
                })
                .collect(),
            passable: review.passable,
        })
    })
    .await
}

#[tauri::command]
pub async fn host_assign_fill_in(
    app: AppHandle,
    track_code: String,
    round_no: u32,
    participant_id: String,
    due_at: Option<i64>,
) -> Result<(), String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        assign_fill_in(
            &db,
            &event.id,
            &track_code,
            round_no,
            &participant_id,
            due_at,
            now_secs(),
        )
        .map_err(|error| error.to_string())?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn host_pass_fill_in(
    app: AppHandle,
    track_code: String,
    round_no: u32,
) -> Result<(), String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        pass_fill_in_unchanged(&db, &event.id, &track_code, round_no, now_secs())
            .map_err(|error| error.to_string())
    })
    .await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FillInListDto {
    offered_to: Option<String>,
    status: String,
    decision_opened: bool,
}

#[tauri::command]
pub async fn host_start_fill_in_list(
    app: AppHandle,
    track_code: String,
    round_no: u32,
    participant_ids: Vec<String>,
) -> Result<FillInListDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let outcome = swap_engine::start_fill_in_list(
            &db,
            &event.id,
            &track_code,
            round_no,
            &participant_ids,
            now_secs(),
        )
        .map_err(|error| error.to_string())?;
        Ok(FillInListDto {
            offered_to: outcome.offered_to,
            status: outcome.status,
            decision_opened: outcome.decision_opened,
        })
    })
    .await
}

#[tauri::command]
pub async fn host_export_reveal_zip(app: AppHandle, path: String) -> Result<String, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let store = open_store(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let bytes = reveal_zip(&db, &store, &event.id).map_err(|error| error.to_string())?;
        fs::write(&path, bytes).map_err(|error| error.to_string())?;
        Ok(path)
    })
    .await
}

/// The host error codes for a starter pack upload (MSW-203).
pub(crate) const CODE_PACK_TOO_LARGE: &str = "MSW-PACK-001";
pub(crate) const CODE_PACK_TYPE: &str = "MSW-PACK-002";
pub(crate) const CODE_PACK_TWO_FORMATS: &str = "MSW-PACK-004";
pub(crate) const CODE_PACK_LOCKED: &str = "MSW-PACK-005";
pub(crate) const CODE_PACK_SEED_OPEN: &str = "MSW-PACK-006";
pub(crate) const CODE_PACK_EMPTY: &str = "MSW-PACK-008";
pub(crate) const CODE_PACK_UNREADABLE: &str = "MSW-PACK-009";

/// The host error codes for a seed round action (MSW-203).
pub(crate) const CODE_SEED_OPEN: &str = "MSW-SEED-001";
pub(crate) const CODE_SEED_CLOSE: &str = "MSW-SEED-002";
pub(crate) const CODE_SEED_EXTEND: &str = "MSW-SEED-003";

fn pack_mib(bytes: u64) -> String {
    // One size form: "20 MB", and one decimal only when the file needs it.
    let size = format!("{:.1}", bytes as f64 / (1024.0 * 1024.0));
    format!("{} MB", size.strip_suffix(".0").unwrap_or(&size))
}

/// The host sentence for a pack upload failure: the cause, then the fix, and
/// the stable code. It names no path and no token.
fn pack_upload_error(error: EngineError, event: &EventRecord) -> String {
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    let label = "starter pack";
    match error {
        EngineError::File(swap_files::FileError::TooLarge { size, max }) => format!(
            "{CODE_PACK_TOO_LARGE}: The file is {} and the limit is {}, so choose a smaller one.",
            pack_mib(size),
            pack_mib(max)
        ),
        EngineError::File(swap_files::FileError::Empty) => format!(
            "{CODE_PACK_EMPTY}: The file is empty, so choose a file that has samples or a module."
        ),
        EngineError::PackTypeRejected { extension } => {
            let chosen = if extension.is_empty() {
                "a file with no extension".to_string()
            } else {
                format!("a .{extension} file")
            };
            format!(
                "{CODE_PACK_TYPE}: A starter pack is a module, a zip, or one .wav/.flac/.mp3/.ogg file, not {chosen}."
            )
        }
        EngineError::PackTwoFormats { first, second } => format!(
            "{CODE_PACK_TWO_FORMATS}: The {label} zip has a .{first} module and a .{second} module, and one pack takes one format, so keep one format."
        ),
        EngineError::PackZipUnreadable => format!(
            "{CODE_PACK_UNREADABLE}: The zip cannot be opened, so choose the file again or make a new zip."
        ),
        EngineError::PackLocked { locked_at } => format!(
            "{CODE_PACK_LOCKED}: The {label} locked on {} when Round 1 opened, and this event keeps it, so use a new event to change it.",
            format_local_time(
                locked_at,
                settings.host_timezone.as_deref().unwrap_or("UTC")
            )
        ),
        EngineError::PackSeedRoundOpen => format!(
            "{CODE_PACK_SEED_OPEN}: Joining has already opened, and the {label} cannot change after it, so use a new event to change it."
        ),
        other => other.to_string(),
    }
}

/// The host sentence for a seed round open failure: the cause, then the fix.
fn seed_open_error(error: EngineError) -> String {
    match error {
        EngineError::WrongEventState {
            state: EventState::Signup,
            ..
        } => format!("{CODE_SEED_OPEN}: Joining is already open, so the event can take seeds."),
        EngineError::WrongEventState { .. } => format!(
            "{CODE_SEED_OPEN}: The event has moved past joining, so joining cannot open again."
        ),
        EngineError::SeedRoundNotOpen => format!(
            "{CODE_SEED_OPEN}: The seed deadline must be in the future, so choose a later time."
        ),
        other => other.to_string(),
    }
}

/// The host sentence for a seed round close failure: the cause, then the fix.
fn seed_close_error(error: EngineError) -> String {
    match error {
        EngineError::SeedMinimum { seeds, minimum } => format!(
            "{CODE_SEED_CLOSE}: At least {minimum} seeds are needed and there are {seeds}, so wait for more seeds."
        ),
        EngineError::NoSeededTracks => format!(
            "{CODE_SEED_CLOSE}: The event has no seeded tracks, so wait for seeds before you close joining."
        ),
        EngineError::NoParticipants => format!(
            "{CODE_SEED_CLOSE}: The event has no active participants, so wait for people to join before you close joining."
        ),
        EngineError::LateSeedsPending { count } => format!(
            "{CODE_SEED_CLOSE}: {count} late seeds wait for a decision, so accept or decline each one."
        ),
        EngineError::WrongEventState { .. } => {
            format!(
                "{CODE_SEED_CLOSE}: Joining is not open, so you cannot fix the participants yet."
            )
        }
        other => other.to_string(),
    }
}

/// The host sentence for a seed deadline move failure: the cause, then the fix.
fn seed_extend_error(error: EngineError) -> String {
    match error {
        EngineError::SeedRoundClosed => {
            format!("{CODE_SEED_EXTEND}: Joining is closed, so its deadline cannot move.")
        }
        EngineError::SeedRoundNotOpen => {
            format!("{CODE_SEED_EXTEND}: Joining is not open, so there is no deadline to move.")
        }
        EngineError::WrongEventState {
            state: EventState::Draft,
            ..
        } => format!(
            "{CODE_SEED_EXTEND}: Joining is not open yet, so there is no seed deadline to move."
        ),
        EngineError::WrongEventState { .. } => format!(
            "{CODE_SEED_EXTEND}: The event has moved past joining, so its deadline cannot move."
        ),
        other => other.to_string(),
    }
}

#[tauri::command]
pub async fn host_upload_pack(app: AppHandle, path: String) -> Result<PackDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let store = open_store(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let source = Path::new(&path);
        let filename = source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "the pack file has no name".to_string())?;
        let bytes = fs::read(source).map_err(|error| error.to_string())?;
        let outcome = upload_pack(&db, &store, &event.id, filename, &bytes, now_secs())
            .map_err(|error| pack_upload_error(error, &event))?;
        Ok(PackDto {
            id: outcome.id,
            filename: filename.to_string(),
            sha256: outcome.sha256,
            size: outcome.size,
            locked: false,
        })
    })
    .await
}

#[tauri::command]
pub async fn host_open_seed_round(
    app: AppHandle,
    deadline_at: i64,
    channel_id: Option<String>,
) -> Result<EventSummaryDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        open_seed_round(
            &db,
            &event.id,
            deadline_at,
            channel_id.as_deref(),
            now_secs(),
        )
        .map_err(seed_open_error)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        summary(&db, &event)
    })
    .await
}

#[tauri::command]
pub async fn host_extend_seed_deadline(
    app: AppHandle,
    deadline_at: i64,
) -> Result<EventSummaryDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        extend_seed_deadline(&db, &event.id, deadline_at, now_secs()).map_err(seed_extend_error)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        summary(&db, &event)
    })
    .await
}

#[tauri::command]
pub async fn host_reopen_seed_round(
    app: AppHandle,
    deadline_at: i64,
) -> Result<EventSummaryDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        reopen_seed_round(&db, &event.id, deadline_at, now_secs())
            .map_err(|error| error.to_string())?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        summary(&db, &event)
    })
    .await
}

#[tauri::command]
pub async fn host_pending_late_seeds(app: AppHandle) -> Result<Vec<LateSeedDto>, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let now = now_secs();
        pending_late_seeds(&db, &event.id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|seed| late_seed_dto(&db, seed, now))
            .collect()
    })
    .await
}

#[tauri::command]
pub async fn host_decide_late_seed(
    app: AppHandle,
    id: String,
    accept: bool,
    reason: Option<String>,
) -> Result<EventSummaryDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        if accept {
            accept_late_seed(&db, &event.id, &id, now_secs()).map_err(|error| error.to_string())?;
        } else {
            reject_late_seed(
                &db,
                &event.id,
                &id,
                reason.as_deref().unwrap_or("not a fit for this event"),
                now_secs(),
            )
            .map_err(|error| error.to_string())?;
        }
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        summary(&db, &event)
    })
    .await
}

#[tauri::command]
pub async fn host_move_round_deadline(
    app: AppHandle,
    round_no: u32,
    deadline_at: i64,
    reason: String,
) -> Result<EventSummaryDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        move_round_deadline(&db, &event.id, round_no, deadline_at, &reason, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        {
            let users: Vec<String> = AssignmentRepo::list_active(db.conn(), &event.id)
                .map(|rows| rows.into_iter().map(|row| row.participant_id).collect())
                .unwrap_or_default();
            app.state::<crate::live_runtime::LiveRuntime>()
                .refresh_cards(&event.id, &users);
        }
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        summary(&db, &event)
    })
    .await
}

/// Pause the whole event (MSW-113). The answer carries the reason when the
/// call was a no-op, so the host sees why nothing changed.
#[tauri::command]
pub async fn host_pause_event(app: AppHandle) -> Result<PauseEventDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let outcome = pause_event(&db, &event.id, now_secs()).map_err(|error| error.to_string())?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        Ok(PauseEventDto {
            changed: outcome.changed,
            reason: outcome.reason,
            shift_secs: outcome.shift_secs,
            event: summary(&db, &event)?,
        })
    })
    .await
}

/// Resume the whole event (MSW-113). Every open deadline moves by the pause
/// length. The answer carries the reason when the call was a no-op.
#[tauri::command]
pub async fn host_resume_event(app: AppHandle) -> Result<PauseEventDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let outcome =
            resume_event(&db, &event.id, now_secs()).map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        if outcome.changed {
            let users: Vec<String> = AssignmentRepo::list_active(db.conn(), &event.id)
                .map(|rows| rows.into_iter().map(|row| row.participant_id).collect())
                .unwrap_or_default();
            app.state::<crate::live_runtime::LiveRuntime>()
                .refresh_cards(&event.id, &users);
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        Ok(PauseEventDto {
            changed: outcome.changed,
            reason: outcome.reason,
            shift_secs: outcome.shift_secs,
            event: summary(&db, &event)?,
        })
    })
    .await
}

/// Keep one starter pack review mark, or ask that person for a new seed
/// (MSW-124). The answer is the remaining open marks, so the card always shows
/// what is still open.
#[tauri::command]
pub async fn host_decide_seed_review(
    app: AppHandle,
    track_code: String,
    keep: bool,
) -> Result<Vec<SeedReviewDto>, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        swap_engine::decide_seed_review(&db, &event.id, &track_code, keep, "Host", now_secs())
            .map_err(|error| error.to_string())?;
        seed_reviews(&db, &event.id)
    })
    .await
}

/// Post the join message to the announcement channel (MSW-240). The copy is the
/// one the host read on mission control. The answer is false when this text is
/// already posted.
#[tauri::command]
pub async fn host_post_join_message(app: AppHandle, content: String) -> Result<bool, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let settings = read_settings(&app).unwrap_or_default();
        let channel = settings.announcement_channel_id.trim().to_string();
        if channel.is_empty() {
            return Err("Map the announcement channel in Settings first.".to_string());
        }
        let queued = swap_engine::post_join_message(&db, &event.id, &channel, &content, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(queued)
    })
    .await
}

/// Add a file for a participant who cannot send it through Discord (MSW-201).
/// The file goes through the participant intake, and a late add marks the turn.
/// A policy refusal can be overridden once with an explicit rule and reason
/// (MSW-118); the next file runs policy again.
#[tauri::command]
pub async fn host_submit_for_participant(
    app: AppHandle,
    event_id: String,
    participant_id: String,
    path: String,
    override_rule: Option<String>,
    override_reason: Option<String>,
) -> Result<ParticipantTurnDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let store = open_store(&app)?;
        let preparer = swap_engine::OpenMptPreparer::discover()
            .map_err(|error| format!("openmpt123 is not available: {error}"))?;
        let over = match (override_rule.as_deref(), override_reason.as_deref()) {
            (None, None) => None,
            (Some(rule), Some(reason)) => {
                let rule = swap_engine::ImportRule::parse(rule)
                    .ok_or_else(|| "Pick the rule that the file breaks.".to_string())?;
                let reason = swap_engine::ImportReason::parse(reason)
                    .ok_or_else(|| "Pick a reason from the list.".to_string())?;
                Some(swap_engine::HostImportOverride { rule, reason })
            }
            _ => return Err("Pick both the rule and the reason, or neither.".to_string()),
        };
        match over {
            Some(over) => add_file_inner(
                &db,
                &store,
                &preparer,
                &event_id,
                &participant_id,
                &path,
                Some(over),
                now_secs(),
            ),
            None => add_file_for_participant(
                &db,
                &store,
                &preparer,
                &event_id,
                &participant_id,
                &path,
                now_secs(),
            ),
        }
    })
    .await
}

/// The host fallback itself, shared by the command and the E2E bridge.
pub(crate) fn add_file_for_participant(
    db: &Db,
    store: &swap_files::BlobStore,
    preparer: &dyn swap_engine::DeliveryPreparer,
    event_id: &str,
    participant_id: &str,
    path: &str,
    now: i64,
) -> Result<ParticipantTurnDto, String> {
    add_file_inner(
        db,
        store,
        preparer,
        event_id,
        participant_id,
        path,
        None,
        now,
    )
}

#[allow(clippy::too_many_arguments)]
fn add_file_inner(
    db: &Db,
    store: &swap_files::BlobStore,
    preparer: &dyn swap_engine::DeliveryPreparer,
    event_id: &str,
    participant_id: &str,
    path: &str,
    over: Option<swap_engine::HostImportOverride>,
    now: i64,
) -> Result<ParticipantTurnDto, String> {
    let bytes = fs::read(path)
        .map_err(|_| "That file cannot be read. Choose the file again.".to_string())?;
    let filename = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "That file name cannot be used. Choose the file again.".to_string())?;
    let request = swap_engine::SubmitRequest {
        event_id,
        user_id: participant_id,
        filename,
        bytes: &bytes,
    };
    // Every host add runs the import policy, so a refusal always names the
    // rule that the host can override (MSW-118).
    let outcome =
        swap_engine::import_for_participant(db, store, preparer, &request, over.as_ref(), now)
            .map_err(add_file_reason)?;
    let assignment = AssignmentRepo::latest_for_participant(db.conn(), event_id, participant_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "That person has no turn to add a file to.".to_string())?;
    let display_name = ParticipantRepo::get(db.conn(), event_id, participant_id)
        .map_err(|error| error.to_string())?
        .map(|person| person.display_name)
        .unwrap_or_else(|| "A participant".to_string());
    Ok(ParticipantTurnDto {
        participant_id: participant_id.to_string(),
        display_name,
        track_code: assignment.track_code,
        round: assignment.round,
        state: assignment_state_label(assignment.status).to_string(),
        due_at: assignment.due_at,
        submitted_at: assignment.submitted_at,
        version: outcome.version,
        late_added_by_host: assignment.late_by_host,
    })
}

/// A plain reason for the host fallback, shown next to the control (MSW-201).
fn add_file_reason(error: EngineError) -> String {
    match error {
        EngineError::NoActiveAssignment => "That person has no turn to add a file to.".to_string(),
        EngineError::DuplicateFile => "That file is already the current version.".to_string(),
        EngineError::FormatChange { current, .. } => {
            format!("That track takes .{current} files. Choose a .{current} file.")
        }
        EngineError::File(swap_files::FileError::TooLarge { .. }) => {
            "That file is too large. Choose a smaller file.".to_string()
        }
        EngineError::File(swap_files::FileError::UnsupportedExtension(extension)) => {
            format!("The .{extension} file type is not allowed. Choose a track file.")
        }
        EngineError::HostImportRefused { rule, detail } => {
            format!("This file breaks {rule}. {detail}")
        }
        EngineError::HostImportUnreadable(_) => {
            "That file cannot be read. The participant must send it again.".to_string()
        }
        EngineError::HostImportNotNeeded => {
            "That file passes the policy. Add it without an override.".to_string()
        }
        EngineError::HostImportRuleMismatch { named, actual } => {
            format!("The override names {named}, but the file breaks {actual}.")
        }
        other => other.to_string(),
    }
}

#[tauri::command]
pub async fn host_lock_roster(app: AppHandle) -> Result<RosterLockDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        lock_host_roster(&db)
    })
    .await
}

fn lock_host_roster(db: &Db) -> Result<RosterLockDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let now = now_secs();
    let outcome = lock_roster(db, &event.id, now).map_err(seed_close_error)?;
    Ok(RosterLockDto {
        active: outcome.active,
        dropped: outcome.dropped,
    })
}

#[tauri::command]
pub async fn host_open_round(app: AppHandle, round: u32) -> Result<RoundOpenDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let now = now_secs();
        let outcome = open_round(&db, &event.id, round, now).map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(RoundOpenDto {
            round,
            offers: outcome.offers,
        })
    })
    .await
}

#[tauri::command]
pub async fn host_reveal(app: AppHandle, album_url: Option<String>) -> Result<RevealDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let store = open_store(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let settings = read_settings(&app).unwrap_or_default();
        let mode = serde_json::from_str::<EventSettings>(&event.settings_json)
            .map(|settings| settings.mode)
            .unwrap_or(Mode::Classic);
        let channel = settings.reveal_channel_id.trim();
        if channel.is_empty() {
            return Err("Map the reveal channel before you reveal the event.".to_string());
        }
        let now = now_secs();
        // D-106: the reveal attaches the album when it fits the upload limit
        // that the transport adapter reports; otherwise it posts the host's
        // link, and no link refuses the publish with the reason.
        match reveal_delivering(
            &db,
            &store,
            &event.id,
            channel,
            swap_discord::UPLOAD_LIMIT_BYTES,
            album_url.as_deref(),
            now,
        ) {
            Ok(outcome) => {
                #[cfg(feature = "live")]
                app.state::<crate::live_runtime::LiveRuntime>().wake();
                Ok(RevealDto {
                    published: true,
                    blocked: Vec::new(),
                    tracks: outcome.tracks.into_iter().map(reveal_track_dto).collect(),
                })
            }
            Err(
                EngineError::PendingAssignments { .. }
                | EngineError::PlanNotFinished { .. }
                | EngineError::TurnUnresolved { .. },
            ) => {
                let titles: std::collections::HashMap<String, String> =
                    reveal_package(&db, &event.id)
                        .map(|package| {
                            package
                                .album
                                .into_iter()
                                .filter_map(|track| {
                                    track.title.map(|title| (track.track_code, title))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                let blockers = publish_blockers(&db, &event.id, &titles, &mode)?;
                Ok(RevealDto {
                    published: false,
                    blocked: blockers,
                    tracks: Vec::new(),
                })
            }
            Err(error) => Err(action_error(error)),
        }
    })
    .await
}

/// The host text when a host action cannot write its change and audit entry.
/// The transaction rolled back, so nothing changed (MSW-147).
pub(crate) const ACTION_NOT_RECORDED: &str =
    "Nothing changed. The app could not record the action. Try again.";

/// A database failure in a host action means the action rolled back. Other
/// engine errors keep their own text.
pub(crate) fn action_error(error: EngineError) -> String {
    match error {
        EngineError::Db(_) => ACTION_NOT_RECORDED.to_string(),
        other => other.to_string(),
    }
}

/// "1 seed is in", "6 seeds are in".
/// R1 #6: one count with its total, then what the rest can do. "6 of 12
/// people sent their first track. The other 6 can still send one until you
/// close joining."
fn first_tracks_line(seeded: usize, missing: usize) -> String {
    let total = seeded + missing;
    let other = if missing == 1 {
        "The other person can".to_string()
    } else {
        format!("The other {missing} can")
    };
    format!(
        "{seeded} of {total} {} sent their first track. {other} still send one until you close joining.",
        if total == 1 { "person" } else { "people" }
    )
}

/// True when no person can take this unresolved turn, so a pass is the only
/// resolution (MSW-253).
fn turn_is_stranded(db: &Db, event_id: &str, turn: &swap_engine::UnresolvedTurn) -> bool {
    // A held turn is never stranded: the person can still send the file, and
    // only the host ends it.
    !turn.held
        && swap_engine::fill_in_candidates(db, event_id, &turn.track_code, turn.round, now_secs())
            .map(|candidates| candidates.is_empty())
            .unwrap_or(false)
        && swap_engine::fill_in_passable(db, event_id, &turn.track_code, turn.round)
            .unwrap_or(false)
}

/// The turns of one exchange round with no resolution yet, and whether no
/// person can take each one. The queue asks only for these turns (MSW-253).
fn unresolved_dtos(
    db: &Db,
    event_id: &str,
    round_index: u32,
) -> Result<Vec<UnresolvedTurnDto>, String> {
    let mut turns = Vec::new();
    for turn in unresolved_turns(db, event_id, round_index).map_err(|error| error.to_string())? {
        let pass_only = turn_is_stranded(db, event_id, &turn);
        turns.push(UnresolvedTurnDto {
            track_code: turn.track_code,
            round_no: turn.round,
            pass_only,
        });
    }
    Ok(turns)
}

/// A pending assignment that blocks the reveal. Assignment rounds are
/// zero-based exchange indexes, so Round = index + 2. The host can see
/// titles, so a titled track reads "Title (Mira's seed)" (D-113). A queue
/// event speaks of batches, not rounds.
/// One blocker line, naming the exact turn and what resolves it.
fn blocker_message(
    mode: &Mode,
    round: u32,
    track: &str,
    title: Option<&str>,
    name: &str,
    expired: bool,
) -> String {
    let cycle = match mode {
        Mode::Classic => format!("Round {round}"),
        Mode::Queue => format!("Batch {}", round.saturating_sub(1)),
    };
    let subject = match title {
        Some(title) => format!("{title} ({track})"),
        None => track.to_string(),
    };
    if expired {
        format!("{cycle}, {subject}: the offer expired.")
    } else {
        format!("{cycle}, {subject}: no final file from {name}.")
    }
}

/// Planned rounds from `first` to `last` that have not opened.
fn unopened_label(first: u32, last: u32) -> String {
    if first == last {
        format!("Round {first} has not opened yet.")
    } else {
        format!("Rounds {first} to {last} have not opened yet.")
    }
}

/// The same checks the engine runs before a reveal, as host copy. Each blocker
/// names the exact turn and carries its round and track, so the reveal can
/// link to the one control that resolves it (MSW-213).
fn publish_blockers(
    db: &Db,
    event_id: &str,
    titles: &std::collections::HashMap<String, String>,
    mode: &Mode,
) -> Result<Vec<PublishBlockerDto>, String> {
    let Some(plan) = PlanRepo::latest(db.conn(), event_id).map_err(|error| error.to_string())?
    else {
        return Ok(Vec::new());
    };
    let participants =
        ParticipantRepo::list_for_event(db.conn(), event_id).map_err(|error| error.to_string())?;
    let owners = track_owners(db, event_id);
    let mut blockers = Vec::new();
    for round in 0..plan.rounds {
        for turn in unresolved_turns(db, event_id, round).map_err(|error| error.to_string())? {
            // A turn that no person can take no longer blocks the reveal: the
            // reveal passes it unchanged (MSW-253).
            if turn_is_stranded(db, event_id, &turn) {
                continue;
            }
            let name = participants
                .iter()
                .find(|person| person.user_id == turn.participant_id)
                .map(|person| person.display_name.clone())
                .unwrap_or_else(|| "the person editing it".to_string());
            let title = titles.get(&turn.track_code).map(String::as_str);
            blockers.push(PublishBlockerDto {
                message: blocker_message(
                    mode,
                    turn.round,
                    &seed_label(&owners, &turn.track_code),
                    title,
                    &name,
                    turn.reason == "the offer expired",
                ),
                track_code: Some(turn.track_code.clone()),
                round_no: Some(turn.round),
            });
        }
    }
    let assignments =
        AssignmentRepo::list_for_event(db.conn(), event_id).map_err(|error| error.to_string())?;
    let mut first_unopened = None;
    for round in 0..plan.rounds {
        let opened = RoundRepo::get(db.conn(), event_id, round + 2)
            .map_err(|error| error.to_string())?
            .is_some_and(|row| row.opened_at.is_some());
        if !opened
            && !assignments
                .iter()
                .any(|assignment| assignment.round == round)
        {
            first_unopened = Some(round + 2);
            break;
        }
    }
    if let Some(first) = first_unopened {
        blockers.push(PublishBlockerDto {
            message: format!(
                "{} Open Round {first} to continue.",
                unopened_label(first, plan.rounds + 1)
            ),
            track_code: None,
            round_no: Some(first),
        });
    }
    Ok(blockers)
}

fn reveal_track_dto(track: TrackCredits) -> RevealTrackDto {
    RevealTrackDto {
        track_code: track.track_code,
        seed_owner_name: track.seed_owner_name,
        seed_owner: track.seed_owner,
        entries: track
            .entries
            .into_iter()
            .map(|entry: CreditEntry| RevealEntryDto {
                round: entry.round,
                display_name: entry.display_name,
                status: format!("{:?}", entry.status),
                fill_in: entry.fill_in,
            })
            .collect(),
    }
}

/// Build the reveal package and register each version for the preview
/// protocol. The caller loads the preview secret before this function checks
/// the current event, so a call on an install without an event creates the
/// secret file.
fn reveal_package_dto(
    secret: &[u8; 32],
    db: &Db,
    store: &swap_files::BlobStore,
) -> Result<RevealPackageDto, String> {
    let Some(event) = current_event(db)? else {
        return Ok(RevealPackageDto {
            event_name: String::new(),
            event_state: "Draft".to_string(),
            published: false,
            publish_blockers: Vec::new(),
            album: Vec::new(),
            posts: Vec::new(),
            album_bytes: None,
            upload_limit: swap_discord::UPLOAD_LIMIT_BYTES,
        });
    };
    let package = reveal_package(db, &event.id).map_err(|error| error.to_string())?;
    let titles: std::collections::HashMap<String, String> = package
        .album
        .iter()
        .filter_map(|track| {
            track
                .title
                .clone()
                .map(|title| (track.track_code.clone(), title))
        })
        .collect();
    let mode = serde_json::from_str::<EventSettings>(&event.settings_json)
        .map(|settings| settings.mode)
        .unwrap_or(Mode::Classic);
    let publish_blockers = if package.published {
        Vec::new()
    } else {
        publish_blockers(db, &event.id, &titles, &mode)?
    };
    // D-106: the dialog needs the album size to know whether the reveal can
    // attach it. Building the ZIP here is the only exact measure; the reveal
    // builds it again at publish.
    // shortcut: the preview builds the whole ZIP to measure it, cache the size when a large event makes the reveal tab slow.
    let album_bytes = reveal_zip(db, store, &event.id)
        .ok()
        .map(|zip| zip.len() as u64);
    Ok(RevealPackageDto {
        event_name: package.event_name,
        event_state: format!("{:?}", package.event_state),
        published: package.published,
        publish_blockers,
        album: package
            .album
            .into_iter()
            .map(|track| RevealShowTrackDto {
                position: track.position,
                track_code: track.track_code,
                title: track.title,
                seed_owner_id: track.seed_owner_id,
                seed_owner_name: track.seed_owner_name,
                credits: track
                    .credits
                    .into_iter()
                    .map(|entry| RevealShowCreditDto {
                        round: entry.round,
                        participant_id: entry.participant_id,
                        display_name: entry.display_name,
                        status: format!("{:?}", entry.status),
                        fill_in: entry.fill_in,
                    })
                    .collect(),
                comments: track
                    .comments
                    .into_iter()
                    .map(|comment| RevealShowCommentDto {
                        id: comment.id,
                        participant_id: comment.participant_id,
                        author_name: comment.author_name,
                        kind: comment.kind,
                        body: comment.body,
                        created_at: comment.created_at,
                    })
                    .collect(),
                versions: track
                    .versions
                    .into_iter()
                    .map(|version| RevealShowVersionDto {
                        version: version.version,
                        holder_id: version.holder_id,
                        holder_name: version.holder_name,
                        role: match version.role {
                            swap_engine::RevealVersionRole::Seed => "seed".to_string(),
                            swap_engine::RevealVersionRole::Edit => "edit".to_string(),
                        },
                        round: version.round,
                        file_id: crate::preview::register(&version.file_id, secret),
                        extension: version.extension,
                        created_at: version.created_at,
                        playable: version.playable,
                        final_version: version.final_version,
                        extra_material: version.extra_material,
                        summary: version.summary,
                    })
                    .collect(),
                stats: RevealShowStatsDto {
                    edits: track.stats.edits,
                    fill_ins: track.stats.fill_ins,
                    skips: track.stats.skips,
                    contributors: track.stats.contributors,
                },
            })
            .collect(),
        posts: package.posts,
        album_bytes,
        upload_limit: swap_discord::UPLOAD_LIMIT_BYTES,
    })
}

#[tauri::command]
pub async fn host_reveal_package(app: AppHandle) -> Result<RevealPackageDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let store = open_store(&app)?;
        let secret = crate::preview::secret(&app)?;
        reveal_package_dto(&secret, &db, &store)
    })
    .await
}

#[tauri::command]
pub async fn host_set_track_title(
    app: AppHandle,
    track_code: String,
    title: String,
) -> Result<RevealPackageDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        set_track_title(&db, &event.id, &track_code, &title, "host", now_secs())
            .map_err(|error| error.to_string())?;
        let store = open_store(&app)?;
        let secret = crate::preview::secret(&app)?;
        reveal_package_dto(&secret, &db, &store)
    })
    .await
}

#[tauri::command]
pub async fn host_add_track_comment(
    app: AppHandle,
    track_code: String,
    participant_id: String,
    kind: String,
    body: String,
) -> Result<RevealPackageDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        add_track_comment(
            &db,
            &event.id,
            &track_code,
            &participant_id,
            &kind,
            &body,
            now_secs(),
        )
        .map_err(|error| error.to_string())?;
        let store = open_store(&app)?;
        let secret = crate::preview::secret(&app)?;
        reveal_package_dto(&secret, &db, &store)
    })
    .await
}

#[tauri::command]
pub async fn host_redact_track_comment(
    app: AppHandle,
    comment_id: String,
) -> Result<RevealPackageDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        redact_track_comment(&db, &comment_id, now_secs()).map_err(|error| error.to_string())?;
        let store = open_store(&app)?;
        let secret = crate::preview::secret(&app)?;
        reveal_package_dto(&secret, &db, &store)
    })
    .await
}

#[tauri::command]
pub async fn host_decide_extension(
    app: AppHandle,
    decision_id: String,
    approve: bool,
    reason: String,
) -> Result<String, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        // The decision card names the turn. Read it before the decision
        // closes it, so an approved extension edits that person's card.
        let owner = swap_db::HostDecisionRepo::get(db.conn(), &decision_id)
            .ok()
            .flatten()
            .and_then(|decision| decision.assignment_id)
            .and_then(|assignment_id| {
                AssignmentRepo::get(db.conn(), assignment_id.as_str())
                    .ok()
                    .flatten()
                    .map(|turn| (turn.event_id, turn.participant_id))
            });
        let outcome =
            swap_engine::decide_extension(&db, &decision_id, approve, &reason, now_secs())
                .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        {
            if let Some((event_id, participant_id)) = owner {
                app.state::<crate::live_runtime::LiveRuntime>()
                    .refresh_cards(&event_id, &[participant_id]);
            }
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        Ok(match outcome.status {
            swap_engine::ExtensionStatus::Approved => "approved",
            swap_engine::ExtensionStatus::Refused => "refused",
            swap_engine::ExtensionStatus::PendingHost => "pending",
        }
        .to_string())
    })
    .await
}

#[tauri::command]
pub async fn host_decide_deadline(
    app: AppHandle,
    assignment_id: String,
    action: String,
    hours: i64,
    reason: String,
) -> Result<(), String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        swap_engine::decide_deadline(&db, &assignment_id, &action, hours, &reason, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        {
            if let Ok(Some(turn)) = AssignmentRepo::get(db.conn(), &assignment_id) {
                app.state::<crate::live_runtime::LiveRuntime>()
                    .refresh_cards(&turn.event_id, &[turn.participant_id]);
            }
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        Ok(())
    })
    .await
}

/// The host accepts the welcome-back card: every deadline that the outage
/// held moves forward by the outage length (D-054).
fn outage_length(seconds: i64) -> String {
    let minutes = (seconds.max(0) + 59) / 60;
    match (minutes / 60, minutes % 60) {
        (0, 1) => "1 minute".to_string(),
        (0, minutes) => format!("{minutes} minutes"),
        (1, 0) => "1 hour".to_string(),
        (hours, 0) => format!("{hours} hours"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

#[tauri::command]
pub async fn host_extend_after_outage(
    app: AppHandle,
    decision_id: String,
) -> Result<usize, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let moved = swap_engine::extend_after_outage(&db, &decision_id, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        {
            let users: Vec<String> = AssignmentRepo::list_active(db.conn(), &event.id)
                .map(|rows| rows.into_iter().map(|row| row.participant_id).collect())
                .unwrap_or_default();
            app.state::<crate::live_runtime::LiveRuntime>()
                .refresh_cards(&event.id, &users);
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        Ok(moved)
    })
    .await
}

#[tauri::command]
pub async fn host_send_outage_note(app: AppHandle, decision_id: String) -> Result<bool, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let settings = read_settings(&app).unwrap_or_default();
        let channel = settings.announcement_channel_id.trim().to_string();
        if channel.is_empty() {
            return Err("Map the announcement channel in Settings first.".to_string());
        }
        let queued = swap_engine::send_outage_note(&db, &decision_id, &channel, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(queued)
    })
    .await
}

#[tauri::command]
pub async fn host_decide_expiry(
    app: AppHandle,
    decision_id: String,
    action: String,
) -> Result<(), String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        decide_expiry(&db, &decision_id, &action, now_secs()).map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn host_plan_edit_candidates(
    app: AppHandle,
    round: u32,
    track_code: String,
) -> Result<Vec<PlanEditCandidateDto>, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        plan_edit_candidates(&db, &event.id, round, &track_code)
            .map(|candidates| {
                candidates
                    .into_iter()
                    .map(|candidate| PlanEditCandidateDto {
                        participant_id: candidate.participant_id,
                        participant_name: candidate.participant_name,
                        current_track: candidate.current_track,
                    })
                    .collect()
            })
            .map_err(|error| friendly_plan_error(&db, &event.id, error))
    })
    .await
}

#[tauri::command]
pub async fn host_edit_plan_assignment(
    app: AppHandle,
    round: u32,
    track_code: String,
    participant_id: String,
    expected_version: u32,
) -> Result<PlanDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        edit_plan_assignment(
            &db,
            &event.id,
            round,
            &track_code,
            &participant_id,
            expected_version,
            now_secs(),
        )
        .map_err(|error| friendly_plan_error(&db, &event.id, error))?;
        plan_data(&db)
    })
    .await
}

fn friendly_plan_error(db: &Db, event_id: &str, error: EngineError) -> String {
    let name = |user_id: &str| {
        ParticipantRepo::get(db.conn(), event_id, user_id)
            .ok()
            .flatten()
            .map(|participant| participant.display_name)
            .unwrap_or_else(|| user_id.to_string())
    };
    match error {
        EngineError::PlanOwnTrack { participant, .. } => {
            format!(
                "{} seeded this track. Choose another person.",
                name(&participant)
            )
        }
        EngineError::PlanRepeat { participant, track } => format!(
            "{} already worked on {} in another round. Choose another person.",
            name(&participant),
            seed_label(&track_owners(db, event_id), &track)
        ),
        EngineError::PlanParticipantNotInRound => {
            "That person is not active and ready in this round.".to_string()
        }
        EngineError::PlanChanged => {
            "The plan changed. Close this dialog and try again.".to_string()
        }
        EngineError::PlanInvalid(_) => {
            "The plan is incomplete. Replace the draft before you edit it.".to_string()
        }
        EngineError::PlanNoChange => "That person is already editing this track.".to_string(),
        EngineError::PlanCellNotFound { .. } => {
            "That assignment is no longer in the plan. Reload the planner.".to_string()
        }
        other => other.to_string(),
    }
}

#[tauri::command]
pub async fn host_start_event(
    app: AppHandle,
    accept_gaps: Option<bool>,
) -> Result<PlanDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let settings = read_settings(&app).unwrap_or_default();
        let channel = settings.announcement_channel_id.trim().to_string();
        let result = start_host_event_with_channel(
            &db,
            if channel.is_empty() {
                None
            } else {
                Some(channel.as_str())
            },
            accept_gaps.unwrap_or(false),
        );
        if result.is_ok() {
            #[cfg(feature = "live")]
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        result
    })
    .await
}

fn start_host_event_with_channel(
    db: &Db,
    channel_id: Option<&str>,
    accept_gaps: bool,
) -> Result<PlanDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let now = now_secs();
    let settings: swap_engine::EventSettings =
        serde_json::from_str(&event.settings_json).unwrap_or_default();
    // The engine writes the state change and the "Event started" audit entry
    // in one transaction (MSW-147).
    if settings.mode == swap_engine::Mode::Queue {
        start_queue_event(db, &event.id, now).map_err(action_error)?;
    } else if accept_gaps {
        start_event_accepting_gaps(db, &event.id, channel_id, now).map_err(action_error)?;
    } else {
        start_event_with_channel(db, &event.id, channel_id, now).map_err(action_error)?;
    }
    plan_data(db)
}

#[tauri::command]
pub async fn host_mission_control(
    app: AppHandle,
    runtime: State<'_, crate::setup_host::BotRuntime>,
) -> Result<MissionControlDto, String> {
    let db = open_db_read(&app)?;
    let mut settings = read_settings(&app).unwrap_or_default();
    if let Ok(status) = crate::setup_host::status(&runtime, &settings.token_storage).await
        && !status.keychain_error
    {
        settings.bot_configured = status.configured;
        settings.token_storage = status.token_storage;
    }
    let gateway = {
        #[cfg(feature = "live")]
        {
            app.state::<crate::live_runtime::LiveRuntime>().health()
        }
        #[cfg(not(feature = "live"))]
        {
            None
        }
    };
    // The lock row is part of the mission payload, so the shell pill is right
    // before the Backups card has ever mounted (MSW-207).
    let writer = crate::backup_host::writer_snapshot(&app, db.conn());
    let audio = app.state::<crate::audio::AudioSupport>().status();
    mission_control_with_health(&db, &settings, gateway, writer, audio)
}

#[cfg(test)]
fn mission_control(db: &Db, settings: &SettingsDto) -> Result<MissionControlDto, String> {
    mission_control_with_health(
        db,
        settings,
        None,
        None,
        crate::audio::AudioStatusDto::missing_for_test(),
    )
}

fn mission_control_with_health(
    db: &Db,
    settings: &SettingsDto,
    gateway: Option<swap_discord::GatewayHealth>,
    writer: Option<crate::backup_host::WriterDto>,
    audio: crate::audio::AudioStatusDto,
) -> Result<MissionControlDto, String> {
    let Some(event) = current_event(db)? else {
        return Ok(MissionControlDto {
            first_run: true,
            event: None,
            bot: bot_health(settings, false, gateway.as_ref()),
            writer,
            next_action: None,
            decisions: Vec::new(),
            activity: Vec::new(),
            timeline: Vec::new(),
            facts: Vec::new(),
            audio,
            join: JoinInfoDto {
                formats: swap_files::DEFAULT_EXTENSIONS
                    .iter()
                    .map(|extension| (*extension).to_string())
                    .collect(),
                max_file_mib: swap_files::DEFAULT_MAX_SIZE / (1024 * 1024),
            },
            late_seeds: Vec::new(),
            queue_overview: None,
            rounds: Vec::new(),
            passed_turns: Vec::new(),
            unresolved: Vec::new(),
            seed_reviews: Vec::new(),
            holes: Vec::new(),
            track_owners: Default::default(),
        });
    };
    let event_summary = summary(db, &event)?;
    let owners = track_owners(db, &event.id);
    let plan = PlanRepo::latest(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let settings_json: EventSettings = serde_json::from_str::<EventSettings>(&event.settings_json)
        .unwrap_or_default()
        .normalized();
    let activity_names: std::collections::HashMap<String, String> =
        ParticipantRepo::list_for_event(db.conn(), &event.id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|participant| (participant.user_id, participant.display_name))
            .collect();
    let activity_pack = PackRepo::get_for_event(db.conn(), &event.id)
        .ok()
        .flatten()
        .map(|pack| pack.id);
    let activity = AuditRepo::page(db.conn(), &event.id, 6, None)
        .map_err(|error| error.to_string())?
        .iter()
        .take(6)
        .map(|entry| ActivityDto {
            id: format!("activity-{}", entry.id),
            at: format_local_time(entry.at, &settings.timezone),
            actor: if entry.actor == "worker" {
                "Bot".to_string()
            } else {
                entry.actor.clone()
            },
            action: audit_action_label(&entry.action),
            subject: entry
                .subject
                .as_deref()
                .map(|subject| readable_subject(subject, &activity_names, activity_pack.as_deref()))
                .unwrap_or_default(),
        })
        .collect();
    let seeded = event_summary.tracks > 0;
    let roster_locked = ParticipantRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .iter()
        .any(|participant| participant.membership == Membership::Active);
    let planned = plan.is_some();
    let queue_mode = settings_json.mode == Mode::Queue;
    let mut timeline = vec![
        TimelineStepDto {
            id: "seeds".to_string(),
            label: "Seeds".to_string(),
            caption: format!(
                "{} {}",
                event_summary.tracks,
                if event_summary.tracks == 1 {
                    "track"
                } else {
                    "tracks"
                }
            ),
            state: step_state(seeded, true),
        },
        TimelineStepDto {
            id: "roster".to_string(),
            label: "Participants".to_string(),
            caption: if roster_locked {
                format!("{} active", event_summary.participants)
            } else {
                "Not locked".to_string()
            },
            state: step_state(roster_locked, seeded),
        },
        TimelineStepDto {
            id: "schedule".to_string(),
            label: "Schedule".to_string(),
            caption: plan
                .as_ref()
                .map(|plan| format!("Version {}", plan.version))
                .unwrap_or_else(|| "Not committed".to_string()),
            state: step_state(planned, roster_locked),
        },
        TimelineStepDto {
            id: "rounds".to_string(),
            label: if queue_mode {
                "Batches".to_string()
            } else {
                "Rounds".to_string()
            },
            caption: if queue_mode {
                "Claim-first".to_string()
            } else {
                format!("{} planned", event_summary.total_rounds)
            },
            state: if matches!(event.state, EventState::Active | EventState::Paused) {
                "current"
            } else if matches!(event.state, EventState::Reveal | EventState::Archived) {
                "done"
            } else {
                "next"
            }
            .to_string(),
        },
        TimelineStepDto {
            id: "reveal".to_string(),
            label: "Reveal".to_string(),
            caption: if queue_mode {
                "When the queue ends".to_string()
            } else {
                "After the final round".to_string()
            },
            state: if matches!(event.state, EventState::Reveal | EventState::Archived) {
                "current"
            } else {
                "next"
            }
            .to_string(),
        },
    ];
    if !timeline.iter().any(|step| step.state == "current")
        && let Some(first_next) = timeline.iter_mut().find(|step| step.state == "next")
    {
        first_next.state = "current".to_string();
    }
    let active_assignments =
        AssignmentRepo::list_active(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let missing_seeds = missing_seed_count(
        &ParticipantRepo::list_for_event(db.conn(), &event.id)
            .map_err(|error| error.to_string())?,
        &TrackRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?,
    );
    let next_action = if matches!(event.state, EventState::Reveal | EventState::Archived) {
        None
    } else if matches!(event.state, EventState::Draft) {
        Some(NextActionDto {
            eyebrow: "Next action".to_string(),
            title: if settings_json.mode == Mode::Queue {
                "Open joining".to_string()
            } else {
                "Open Round 1".to_string()
            },
            // D-117: the starter pack is optional, so the step names only the
            // deadline.
            detail: if settings_json.mode == Mode::Queue {
                "Set the seed deadline. During joining, each person sends one first track, their seed.".to_string()
            } else {
                "Set the seed deadline. In Round 1, each person makes a seed.".to_string()
            },
            action_label: if settings_json.mode == Mode::Queue {
                "Set up joining".to_string()
            } else {
                "Set up Round 1".to_string()
            },
            secondary_label: None,
            tone: "attention".to_string(),
        })
    } else if matches!(event.state, EventState::Active) {
        let current_index = event_summary.round.checked_sub(2);
        let turns = current_index
            .map(|index| unresolved_turns(db, &event.id, index))
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or_default();
        // A stranded turn is one that no person can take. Opening the next
        // round passes it unchanged, so it is not a dead end (MSW-253).
        let only_stranded = !turns.is_empty()
            && turns
                .iter()
                .all(|turn| turn_is_stranded(db, &event.id, turn));
        let unresolved_here = !turns.is_empty() && !only_stranded;
        if settings_json.mode == Mode::Queue {
            // The queue sends each batch by itself at the release time. The
            // host can send one sooner, but only a batch that makes an offer
            // is a call: right after the start every ready person holds an
            // offer, and a button that sends nothing is a dead end (MSW-279).
            let now = now_secs();
            let offers = swap_engine::queue_wave_preview(db, &event.id, now).unwrap_or(0);
            // The release time is on the queue card in the host's format, so
            // this line does not repeat it in a second format.
            // R1 #8: the batch goes by itself, so this is optional. The UI
            // shows the quiet line and a secondary "Send now".
            (offers > 0).then(|| NextActionDto {
                eyebrow: "Next batch".to_string(),
                title: "Send the next batch now".to_string(),
                detail: format!(
                    "The queue sends each batch by itself at its release time. Send now makes {} sooner.",
                    if offers == 1 {
                        "1 offer".to_string()
                    } else {
                        format!("{offers} offers")
                    },
                ),
                action_label: "Send now".to_string(),
                secondary_label: None,
                tone: "info".to_string(),
            })
        } else if !active_assignments.is_empty() {
            None
        } else if unresolved_here {
            // MSW-213: a turn still has no resolution, so the round is not
            // complete. The queue names the turn and the one control that
            // closes the round waits.
            None
        } else if event_summary.round < event_summary.total_rounds {
            let next_round = if event_summary.round == 0 {
                2
            } else {
                event_summary.round + 1
            };
            Some(NextActionDto {
                eyebrow: "Next action".to_string(),
                title: format!("Open round {next_round}"),
                detail: "Every track in the current round is resolved. Open the next round when you are ready.".to_string(),
                action_label: format!("Open Round {next_round}"),
                secondary_label: None,
                tone: "attention".to_string(),
            })
        } else if event_summary.total_rounds > 0 {
            Some(reveal_next_action(
                !settings.reveal_channel_id.trim().is_empty(),
            ))
        } else {
            None
        }
    } else if matches!(event.state, EventState::Paused) {
        None
    } else if !roster_locked && event_summary.tracks > 0 {
        let missing = missing_seeds;
        Some(NextActionDto {
            eyebrow: "Next action".to_string(),
            title: "Close joining".to_string(),
            detail: if settings_json.mode == Mode::Queue {
                if missing == 0 {
                    "All seeds are in. Close joining to lock the participants, then start the queue."
                        .to_string()
                } else {
                    format!(
                        "{} Close joining locks the participants, then you start the queue.",
                        first_tracks_line(event_summary.tracks, missing)
                    )
                }
            } else if missing == 0 {
                "All seeds are in. Close joining locks the participants. Then build the schedule."
                    .to_string()
            } else {
                format!(
                    "{} After that, a person without one leaves the event and gets one message.",
                    first_tracks_line(event_summary.tracks, missing)
                )
            },
            action_label: "Close joining".to_string(),
            secondary_label: None,
            tone: "attention".to_string(),
        })
    } else if !roster_locked {
        // An open seed round owns the next step: the Seeds decision carries
        // the copy action, so no separate next action competes with it.
        if event_summary.seed_round_open {
            None
        } else {
            Some(NextActionDto {
                eyebrow: "Next action".to_string(),
                title: "Invite the first people".to_string(),
                detail: "The event exists. Share the join instructions so people can send one seed track to the bot.".to_string(),
                action_label: if settings_json.mode == Mode::Queue {
                "Set up joining".to_string()
            } else {
                "Set up Round 1".to_string()
            },
                secondary_label: None,
                tone: "info".to_string(),
            })
        }
    } else if settings_json.mode == Mode::Queue {
        let active_participants = event_summary
            .participants
            .saturating_sub(event_summary.fill_ins);
        let target_ok = active_participants == event_summary.tracks
            && settings_json
                .queue_expected_songs
                .is_none_or(|expected| expected as usize == event_summary.tracks);
        if target_ok {
            Some(NextActionDto {
                eyebrow: "Next action".to_string(),
                title: "Start the queue".to_string(),
                detail: "The participants are fixed. Starting the queue freezes the claim and edit windows and opens the first batch.".to_string(),
                action_label: "Start queue".to_string(),
                secondary_label: None,
                tone: "attention".to_string(),
            })
        } else {
            Some(NextActionDto {
                eyebrow: "Next action".to_string(),
                title: "Match the tracks to the participants".to_string(),
                detail: format!(
                    "The queue needs one track for each of the {} active participants, and the event has {}. Change the expected tracks or the seeds before you start.",
                    active_participants, event_summary.tracks
                ),
                action_label: "Open event setup".to_string(),
                secondary_label: None,
                tone: "attention".to_string(),
            })
        }
    } else if !planned {
        Some(NextActionDto {
            eyebrow: "Next action".to_string(),
            title: "Build the schedule".to_string(),
            detail: "The participants are in. Generate the draft schedule and check the matrix before anyone edits.".to_string(),
            action_label: "Open schedule planner".to_string(),
            secondary_label: None,
            tone: "info".to_string(),
        })
    } else {
        Some(NextActionDto {
            eyebrow: "Next action".to_string(),
            title: "Lock the schedule".to_string(),
            detail: "Review the assignment matrix, then lock the plan.".to_string(),
            action_label: "Open schedule planner".to_string(),
            secondary_label: None,
            tone: "attention".to_string(),
        })
    };
    let mut decisions = Vec::new();
    if !roster_locked && event_summary.seed_round_open && missing_seeds > 0 {
        decisions.push(DecisionDto {
            id: "missing-seeds".to_string(),
            kind: "Seeds".to_string(),
            title: format!(
                "{} of {} people sent their first track",
                event_summary.tracks,
                event_summary.tracks + missing_seeds
            ),
            detail: format!(
                "The other {missing_seeds} can still send one until you close joining. After that, a person without one leaves the event and gets one message."
            ),
            due: "Before you close joining".to_string(),
            action_label: "Review".to_string(),
            assignment_id: None,
            decision_id: None,
            requested_hours: None,
            deadline: None,
            new_deadline: None,
            new_deadline_at: None,
            extensions_used: None,
            due_at: None,
            track_code: None,
            round_no: None,
            can_reoffer: false,
            holder_name: None,
            holder_state: None,
            holder_id: None,
            outage_from: None,
            outage_to: None,
            pass_only: false,
        });
    }
    // MSW-258: a refused seed is a host alert. One card per participant,
    // track, and reason. The card names the reason and the fix, and never the
    // track code. An accepted seed resolves the row, so the card goes. The
    // card lives while the app still takes seeds: the open seed round, or an
    // queue event that accepts late seeds.
    // D-117: late tracks wait for the host only until joining closes.
    if !roster_locked
        && event_summary.seed_round_open
        && let Ok(refusals) = swap_db::SeedRefusalRepo::list_open(db.conn(), &event.id)
    {
        for refusal in refusals {
            decisions.push(DecisionDto {
                id: format!("seed-refused-{}-{}", refusal.user_id, refusal.reason_code),
                kind: "Seeds".to_string(),
                title: format!("{} sent a seed that was refused", refusal.display_name),
                detail: format!(
                    "File {}: {} {}",
                    refusal.filename, refusal.reason, refusal.fix
                ),
                due: "Before you close joining".to_string(),
                action_label: "Review participants".to_string(),
                assignment_id: None,
                decision_id: None,
                requested_hours: None,
                deadline: None,
                new_deadline: None,
                new_deadline_at: None,
                extensions_used: None,
                due_at: Some(refusal.created_at),
                track_code: None,
                round_no: None,
                can_reoffer: false,
                holder_name: Some(refusal.display_name.clone()),
                holder_state: None,
                holder_id: None,
                outage_from: None,
                outage_to: None,
                pass_only: false,
            });
        }
    }
    // A decision from an earlier phase is not a call to action. The reveal
    // closes every open decision; an older backup can still hold one, so the
    // mission never shows a card from a finished event or a closed round.
    if !matches!(event.state, EventState::Reveal | EventState::Archived)
        && let Ok(open) = swap_db::HostDecisionRepo::list_open(db.conn(), &event.id)
    {
        let assignments = AssignmentRepo::list_for_event(db.conn(), &event.id).unwrap_or_default();
        let participants =
            ParticipantRepo::list_for_event(db.conn(), &event.id).unwrap_or_default();
        for decision in open {
            let mut outage_shift = "by the outage length".to_string();
            let mut pass_only = false;
            let assignment = decision
                .assignment_id
                .as_deref()
                .and_then(|id| assignments.iter().find(|assignment| assignment.id == id));
            if assignment.is_some_and(|assignment| assignment.round + 2 < event_summary.round) {
                continue;
            }
            let track_code = assignment
                .map(|assignment| assignment.track_code.clone())
                .unwrap_or_default();
            // D-113: the host reads the seed owner, never the code.
            let track = assignment
                .map(|assignment| seed_label(&owners, &assignment.track_code))
                .unwrap_or_else(|| "the track".to_string());
            let participant = assignment
                .and_then(|assignment| {
                    participants
                        .iter()
                        .find(|participant| participant.user_id == assignment.participant_id)
                })
                .or_else(|| {
                    decision.id.strip_prefix("restore:").and_then(|user_id| {
                        participants
                            .iter()
                            .find(|participant| participant.user_id == user_id)
                    })
                });
            let mut outage_window: Option<(i64, i64)> = None;
            let (kind, title, detail) = if decision.kind == "extension" {
                (
                    "Extension",
                    format!(
                        "{} asked for {} more hours",
                        participant
                            .map(|participant| participant.display_name.as_str())
                            .unwrap_or("A participant"),
                        decision.requested_hours.unwrap_or(6)
                    ),
                    format!(
                        "{} keeps the person editing it until the host decides. The deadline does not move yet.",
                        capital(&track)
                    ),
                )
            } else if decision.kind == "fill_in" {
                let round_no = assignment
                    .map(|assignment| assignment.round + 2)
                    .unwrap_or(2);
                let next: Vec<String> =
                    fill_in_candidates(db, &event.id, &track_code, round_no, now_secs())
                        .unwrap_or_default()
                        .into_iter()
                        .take(3)
                        .map(|candidate| match candidate.tier {
                            swap_engine::FillInTier::Volunteer => candidate.display_name,
                            swap_engine::FillInTier::ExtraTurn => {
                                format!("{} (extra turn)", candidate.display_name)
                            }
                        })
                        .collect();
                pass_only = next.is_empty()
                    && swap_engine::fill_in_passable(db, &event.id, &track_code, round_no)
                        .unwrap_or(false);
                (
                    "Fill-in",
                    format!("{} needs someone to take it", capital(&track)),
                    if next.is_empty() {
                        if settings_json.mode == Mode::Queue {
                            "No person can take the track now. If you send the next batch, the track passes unchanged.".to_string()
                        } else {
                            "No person can take the track now. If you open the next round, the track passes unchanged.".to_string()
                        }
                    } else {
                        format!("Next eligible: {}.", next.join(", "))
                    },
                )
            } else if decision.kind == "outage" {
                let hold = swap_db::OutageHoldRepo::get(db.conn(), &decision.id)
                    .ok()
                    .flatten();
                let length = hold
                    .as_ref()
                    .map(|hold| outage_length(hold.offline_to - hold.offline_from))
                    .unwrap_or_else(|| "an unknown time".to_string());
                outage_window = hold.map(|hold| (hold.offline_from, hold.offline_to));
                outage_shift = length.clone();
                let tracks = swap_engine::outage_held_tracks(db, &event.id, &decision.id)
                    .unwrap_or_default();
                let tracks: Vec<String> = tracks
                    .iter()
                    .map(|code| seed_label(&owners, code))
                    .collect();
                let held = match tracks.as_slice() {
                    [] => "No deadline fell inside the window.".to_string(),
                    [one] => format!(
                        "1 deadline passed while the bot was offline: {one}. It is on hold, so nothing expired."
                    ),
                    many => format!(
                        "{} deadlines passed while the bot was offline: {}. They are on hold, so nothing expired.",
                        many.len(),
                        many.join(", ")
                    ),
                };
                // The messages that never left the bot, one line per person
                // (MSW-270). A queued offer is re-offered, not counted as
                // expired.
                let undelivered = swap_db::OutageUndeliveredRepo::list(db.conn(), &decision.id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|record| record.line)
                    .collect::<Vec<_>>();
                let messages = if undelivered.is_empty() {
                    "People whose join command never reached the bot cannot be listed; the announcement tells everyone in the outage window to run /swap join again."
                        .to_string()
                } else {
                    format!(
                        "These messages did not leave the bot: {}. A queued offer is offered again with a new claim window. Everyone in the window must run /swap join again.",
                        undelivered.join("; ")
                    )
                };
                (
                    "Outage",
                    format!("The bot was offline for {length}"),
                    format!(
                        "{held} Extend {length} gives the time back, and the bot tells each person editing the new deadline. {messages}"
                    ),
                )
            } else if decision.kind == "restore" {
                (
                    "Restore",
                    format!(
                        "{} asked to come back",
                        participant
                            .map(|participant| participant.display_name.as_str())
                            .unwrap_or("A person")
                    ),
                    "Restore puts the person back in the event. Decline closes the ask. The person reads one message either way.".to_string(),
                )
            } else if decision.kind == "expiry" {
                (
                    "Expiry",
                    format!(
                        "{} did not claim {track}",
                        participant
                            .map(|participant| participant.display_name.as_str())
                            .unwrap_or("A participant")
                    ),
                    "They can still get this track later. Pause them, offer the track again, or close the alert."
                        .to_string(),
                )
            } else {
                (
                    "Deadline",
                    format!(
                        "{} missed the deadline for {track}",
                        participant
                            .map(|participant| participant.display_name.as_str())
                            .unwrap_or("A participant")
                    ),
                    if settings_json.mode == Mode::Queue {
                        "The track stays with the person editing it until you choose. Mark missed: it goes back to the queue."
                    } else {
                        "The track stays with the person editing it until you choose. Mark missed: the host decides what happens next."
                    }
                    .to_string(),
                )
            };
            // The welcome-back card became due when the bot came back.
            let due_at = if decision.kind == "outage" {
                Some(decision.created_at)
            } else {
                assignment.and_then(|assignment| assignment.due_at)
            };
            let hours = decision.requested_hours.unwrap_or(6);
            let deadline = due_at.map(|at| format_local_time(at, &settings.timezone));
            let new_deadline_at = due_at.map(|at| at.max(now_secs()) + hours * 3_600);
            let new_deadline = new_deadline_at.map(|at| format_local_time(at, &settings.timezone));
            let extensions_used = assignment
                .and_then(|assignment| DeadlineRepo::get(db.conn(), &assignment.id).ok().flatten())
                .map(|deadline| deadline.extension_count);
            let holder_name = participant.map(|person| person.display_name.clone());
            let holder_state =
                assignment.map(|assignment| assignment_state_label(assignment.status).to_string());
            decisions.push(DecisionDto {
                id: format!("host-{}", decision.id),
                kind: kind.to_string(),
                title,
                detail,
                due: "Awaiting host".to_string(),
                // The outage card names its one action with the length.
                action_label: if decision.kind == "outage" {
                    format!("Extend {outage_shift}")
                } else {
                    "Review".to_string()
                },
                assignment_id: decision.assignment_id.clone(),
                decision_id: Some(decision.id),
                requested_hours: decision.requested_hours,
                deadline,
                new_deadline,
                new_deadline_at,
                extensions_used,
                due_at,
                track_code: assignment.map(|assignment| assignment.track_code.clone()),
                round_no: assignment.map(|assignment| assignment.round + 2),
                // D-118: a re-offer is the engine's last resort, never a host card.
                can_reoffer: false,
                holder_name,
                holder_state,
                holder_id: participant.map(|person| person.user_id.clone()),
                pass_only,
                outage_from: outage_window.map(|(from, _)| from),
                outage_to: outage_window.map(|(_, to)| to),
            });
        }
    }
    let mut facts = vec![
        EventFactDto {
            label: "Mode".to_string(),
            // The two names the host chose on the setup card (MSW-238).
            value: match settings_json.mode {
                Mode::Classic => "Rounds".to_string(),
                Mode::Queue => "Queue".to_string(),
            },
        },
        EventFactDto {
            label: "People".to_string(),
            value: if roster_locked && event_summary.fill_ins > 0 {
                format!(
                    "{} active, including {} without a seed",
                    event_summary.participants, event_summary.fill_ins
                )
            } else if roster_locked {
                format!("{} active", event_summary.participants)
            } else {
                format!("{} signed up", event_summary.participants)
            },
        },
        EventFactDto {
            label: "Tracks".to_string(),
            value: format!("{} anonymous tracks", event_summary.tracks),
        },
        EventFactDto {
            label: "Round length".to_string(),
            value: if settings_json.round_window_secs == settings_json.final_round_window_secs {
                format!("{} hours", settings_json.round_window_secs / 3600)
            } else {
                format!(
                    "{} hours · final round {} hours",
                    settings_json.round_window_secs / 3600,
                    settings_json.final_round_window_secs / 3600
                )
            },
        },
        EventFactDto {
            label: "Timezone".to_string(),
            value: settings.timezone.clone(),
        },
        EventFactDto {
            label: "Audio previews".to_string(),
            value: match audio.origin.as_str() {
                "bundled" => "Bundled copy".to_string(),
                "path" => "openmpt123 on PATH".to_string(),
                _ => "Off: A/B check unverified".to_string(),
            },
        },
    ];
    // Every track the next round waits on, not only the fill-ins: each open
    // assignment with its holder, and late or its due time.
    if settings_json.mode == Mode::Classic {
        let participants =
            ParticipantRepo::list_for_event(db.conn(), &event.id).unwrap_or_default();
        let mut open = AssignmentRepo::list_active(db.conn(), &event.id).unwrap_or_default();
        open.sort_by(|left, right| left.track_code.cmp(&right.track_code));
        let waits: Vec<String> = open
            .iter()
            .map(|assignment| {
                let name = participants
                    .iter()
                    .find(|participant| participant.user_id == assignment.participant_id)
                    .map(|participant| participant.display_name.as_str())
                    .unwrap_or("a fill-in");
                let when = if assignment.status == AssignmentStatus::Overdue {
                    "late".to_string()
                } else {
                    assignment
                        .due_at
                        // A narrow card must not break the date in two.
                        .map(|at| {
                            format!(
                                "due {}",
                                format_local_time(at, &settings.timezone).replace(' ', "\u{a0}")
                            )
                        })
                        .unwrap_or_else(|| "due with the round".to_string())
                };
                format!(
                    "{} ({name}, {when})",
                    capital(&seed_label(&owners, &assignment.track_code))
                )
            })
            .collect();
        if !waits.is_empty() {
            facts.push(EventFactDto {
                label: "Next round waits on".to_string(),
                value: waits.join("; "),
            });
        }
    }
    if settings_json.mode == Mode::Queue {
        facts.retain(|fact| fact.label != "Round length");
        facts.insert(
            3,
            EventFactDto {
                label: "Expected tracks".to_string(),
                value: settings_json
                    .queue_expected_songs
                    .map(|songs| songs.to_string())
                    .unwrap_or_else(|| event_summary.tracks.to_string()),
            },
        );
        facts.insert(
            4,
            EventFactDto {
                label: "Claim cap".to_string(),
                value: settings_json
                    .queue_claims_per_participant
                    .map(|claims| claims.to_string())
                    .unwrap_or_else(|| "From the participants".to_string()),
            },
        );
        let (first_wave, second_wave) = queue_release_wall_times(&settings_json);
        facts.insert(
            5,
            EventFactDto {
                label: "Release".to_string(),
                value: format!(
                    "{} and {} {}, two batches",
                    first_wave,
                    second_wave,
                    settings_json.host_timezone.as_deref().unwrap_or("UTC")
                ),
            },
        );
    }
    let late_seeds = pending_late_seeds(db, &event.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|seed| late_seed_dto(db, seed, now_secs()))
        .collect::<Result<Vec<_>, _>>()?;
    let queue_overview = if settings_json.mode == Mode::Queue {
        let coverage = queue_coverage(db, &event.id).map_err(|error| error.to_string())?;
        let release = next_queue_release(db, &event.id, now_secs()).ok();
        let mut counts: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for gap in &coverage.gaps {
            *counts.entry(gap.reason.clone()).or_default() += 1;
        }
        Some(QueueOverviewDto {
            expected_songs: settings_json.queue_expected_songs,
            tracks: coverage.tracks,
            people: coverage.participants,
            exposed_pairs: coverage.exposed_pairs,
            possible_pairs: coverage.possible_pairs,
            offered_pairs: coverage.offered_pairs,
            claimed_handoffs: coverage.claimed_handoffs,
            target_handoffs: coverage.target_handoffs,
            waiting_claims: coverage.waiting_claims,
            paused: swap_engine::counts::paused(
                &ParticipantRepo::list_for_event(db.conn(), &event.id)
                    .map_err(|error| error.to_string())?,
            ),
            gap_count: coverage.gaps.len(),
            gap_reasons: counts
                .into_iter()
                .map(|(reason, count)| GapReasonDto { reason, count })
                .collect(),
            gaps: coverage
                .gaps
                .iter()
                .take(50)
                .map(|gap| QueueGapDto {
                    track_code: gap.track_code.clone(),
                    participant_id: gap.participant_id.clone(),
                    reason: gap.reason.clone(),
                })
                .collect(),
            next_wave: release.map(|release| release.next_wave).unwrap_or(0),
            next_release_at: release.map(|release| release.next_at).unwrap_or(0),
        })
    } else {
        None
    };
    let rounds = round_rows(db, &event, &event_summary)?;
    let unresolved = if settings_json.mode == Mode::Classic {
        event_summary
            .round
            .checked_sub(2)
            .filter(|_| {
                matches!(
                    event.state,
                    EventState::Active | EventState::Paused | EventState::Signup
                )
            })
            .map(|index| unresolved_dtos(db, &event.id, index))
            .transpose()?
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut passed: Vec<(u32, String)> = swap_engine::host_passed_slots(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .collect();
    passed.sort();
    let passed_turns = passed
        .into_iter()
        .map(|(round, track_code)| PassedTurnDto { round, track_code })
        .collect();
    let seed_reviews = seed_reviews(db, &event.id)?;
    // A person who left leaves a gap with no assignment row (D-051), so no
    // unfinished turn and no gap cell can name it (MSW-259).
    let holes = if settings_json.mode == Mode::Classic && event_summary.round >= 2 {
        left_holes(db, &event.id, event_summary.round)?
    } else {
        Vec::new()
    };
    Ok(MissionControlDto {
        first_run: false,
        event: Some(event_summary),
        bot: bot_health(settings, true, gateway.as_ref()),
        writer,
        next_action,
        decisions,
        activity,
        timeline,
        facts,
        join: JoinInfoDto {
            formats: settings_json.track_extensions(),
            max_file_mib: settings_json.max_file_bytes / (1024 * 1024),
        },
        late_seeds,
        queue_overview,
        rounds,
        audio,
        passed_turns,
        unresolved,
        seed_reviews,
        holes,
        track_owners: owners,
    })
}

/// The open starter pack review marks of one event (MSW-124).
fn seed_reviews(db: &Db, event_id: &str) -> Result<Vec<SeedReviewDto>, String> {
    Ok(swap_engine::seed_reviews(db, event_id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|review| SeedReviewDto {
            track_code: review.track_code,
            display_name: review.display_name,
            reasons: review.reasons,
            fix: review.fix,
            flagged_at: review.flagged_at,
        })
        .collect())
}

/// The holes of one round that no assignment row carries. Only a person who
/// left reaches this list (D-051); every other hole has a row for the fill-in
/// card to fill.
fn left_holes(db: &Db, event_id: &str, round_no: u32) -> Result<Vec<HoleDto>, String> {
    let holes =
        swap_engine::left_holes(db, event_id, round_no).map_err(|error| error.to_string())?;
    if holes.is_empty() {
        return Ok(Vec::new());
    }
    let participants =
        ParticipantRepo::list_for_event(db.conn(), event_id).map_err(|error| error.to_string())?;
    Ok(holes
        .into_iter()
        .map(|hole| HoleDto {
            display_name: participants
                .iter()
                .find(|participant| participant.user_id == hole.participant_id)
                .map(|participant| participant.display_name.clone())
                .unwrap_or_else(|| "a person who left".to_string()),
            round_no: hole.round_no,
            track_code: hole.track_code,
            participant_id: hole.participant_id,
            reason: "the person left".to_string(),
        })
        .collect())
}

/// Build the round pattern rows. R1 is the seed round. Exchange rounds are
/// R2..RN; the engine stores them as zero-based assignment rounds.
fn round_rows(
    db: &Db,
    event: &EventRecord,
    event_summary: &EventSummaryDto,
) -> Result<Vec<RoundRowDto>, String> {
    let tracks =
        TrackRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    if tracks.is_empty() || settings.mode == Mode::Queue {
        return Ok(Vec::new());
    }
    let seed_round = RoundRepo::get(db.conn(), &event.id, 1).map_err(|error| error.to_string())?;
    let mut rows = vec![RoundRowDto {
        round: 1,
        kind: "seed".to_string(),
        state: if event_summary.seed_round_open {
            "current"
        } else {
            "done"
        }
        .to_string(),
        deadline_at: seed_round.and_then(|round| round.deadline_at),
        cells: tracks.iter().map(|_| "submitted".to_string()).collect(),
        track_codes: tracks.iter().map(|track| track.code.clone()).collect(),
    }];
    let assignments =
        AssignmentRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    // One pass for every exchange round: the per-round call reloaded the plan,
    // the assignments, and the passed slots inside the loop (MSW-261).
    let round_indexes: Vec<u32> = (0..event_summary.exchange_rounds).collect();
    let unresolved_by_round =
        unresolved_turns_for_rounds(db, &event.id, &round_indexes).unwrap_or_default();
    for index in 0..event_summary.exchange_rounds {
        let round_no = index + 2;
        let cells: Vec<String> = tracks
            .iter()
            .map(|track| {
                let latest = assignments
                    .iter()
                    .filter(|assignment| {
                        assignment.round == index && assignment.track_code == track.code
                    })
                    .max_by_key(|assignment| assignment.created_at);
                match latest.map(|assignment| assignment.status) {
                    None => "planned",
                    Some(AssignmentStatus::Submitted) => "submitted",
                    Some(AssignmentStatus::Claimed) | Some(AssignmentStatus::Overdue) => "working",
                    Some(AssignmentStatus::Offered) => "offered",
                    Some(_) => "gap",
                }
                .to_string()
            })
            .collect();
        let opened = cells.iter().any(|cell| cell != "planned");
        let resolved = opened
            && unresolved_by_round
                .get(&index)
                .is_none_or(|turns| turns.is_empty())
            && cells
                .iter()
                .all(|cell| cell == "submitted" || cell == "gap");
        let record =
            RoundRepo::get(db.conn(), &event.id, round_no).map_err(|error| error.to_string())?;
        // The round row is the truth. An open round with no offers has no
        // assignment cells, but it is still the current round.
        let state = match record.as_ref().map(|round| round.status) {
            Some(RoundStatus::Open) => "current",
            Some(RoundStatus::Closed | RoundStatus::Cancelled) => "done",
            _ if !opened => "planned",
            _ if resolved
                && (round_no < event_summary.round
                    || matches!(event.state, EventState::Reveal | EventState::Archived)) =>
            {
                "done"
            }
            _ => "current",
        };
        let deadline_at = record.and_then(|round| round.deadline_at);
        rows.push(RoundRowDto {
            round: round_no,
            kind: "exchange".to_string(),
            state: state.to_string(),
            deadline_at,
            cells,
            track_codes: tracks.iter().map(|track| track.code.clone()).collect(),
        });
    }
    Ok(rows)
}

/// Signed-up participants without a seed. Dedicated fill-ins never need one.
fn missing_seed_count(
    participants: &[swap_db::ParticipantRecord],
    tracks: &[swap_db::TrackRecord],
) -> usize {
    participants
        .iter()
        .filter(|participant| {
            participant.role == Role::Participant
                && matches!(
                    participant.membership,
                    Membership::SignedUp | Membership::Seeded | Membership::Active
                )
                && !tracks
                    .iter()
                    .any(|track| track.owner_id == participant.user_id)
        })
        .count()
}

fn step_state(done: bool, prerequisite: bool) -> String {
    if done {
        "done".to_string()
    } else if prerequisite {
        "current".to_string()
    } else {
        "next".to_string()
    }
}

fn bot_health(
    settings: &SettingsDto,
    has_event: bool,
    gateway: Option<&swap_discord::GatewayHealth>,
) -> BotHealthDto {
    if !settings.bot_configured {
        BotHealthDto {
            status: "Not configured".to_string(),
            label: "No bot connected".to_string(),
            detail: "Connect a bot key to send offers and collect files.".to_string(),
            last_seen: None,
        }
    } else if let Some(health) = gateway {
        let (status, detail) = match health.state {
            swap_discord::GatewayState::Online => (
                "Online",
                "Connected to Discord. Offers and receipts can leave the outbox.",
            ),
            swap_discord::GatewayState::Starting => (
                "Connecting",
                health
                    .last_error
                    .as_deref()
                    .unwrap_or("Starting the gateway."),
            ),
            swap_discord::GatewayState::Reconnecting => (
                "Reconnecting",
                health
                    .last_error
                    .as_deref()
                    .unwrap_or("Trying to reach Discord."),
            ),
            swap_discord::GatewayState::Failed => (
                "Offline",
                health
                    .last_error
                    .as_deref()
                    .unwrap_or("The gateway failed."),
            ),
            swap_discord::GatewayState::Stopped => ("Offline", "The gateway is stopped."),
        };
        BotHealthDto {
            status: status.to_string(),
            label: if settings.bot_identity.is_empty() {
                "Monsquaz Bot".to_string()
            } else {
                settings.bot_identity.clone()
            },
            detail: detail.to_string(),
            last_seen: health
                .connected_at
                .map(|at| format_local_time(at, &settings.timezone)),
        }
    } else if has_event {
        BotHealthDto {
            status: "Offline".to_string(),
            label: if settings.bot_identity.is_empty() {
                "Monsquaz Bot".to_string()
            } else {
                settings.bot_identity.clone()
            },
            detail: "The gateway is not running. Start the bot to send offers.".to_string(),
            last_seen: None,
        }
    } else {
        BotHealthDto {
            status: "Offline".to_string(),
            label: "Monsquaz Bot".to_string(),
            detail: "The gateway is not running. Start the bot when the event opens.".to_string(),
            last_seen: None,
        }
    }
}

#[tauri::command]
pub async fn host_audit_log(
    app: AppHandle,
    limit: Option<u32>,
    before_id: Option<i64>,
) -> Result<AuditPageDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let settings = read_settings(&app).unwrap_or_default();
        audit_page(
            &db,
            &settings,
            limit.map(|limit| limit as usize).unwrap_or(AUDIT_PAGE_SIZE),
            before_id,
        )
    })
    .await
}

/// The default page of the audit log. The view loads older pages on request,
/// so it never renders or transfers the whole log (MSW-261).
const AUDIT_PAGE_SIZE: usize = 200;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditPageDto {
    entries: Vec<AuditEntryDto>,
    has_more: bool,
    total: usize,
    /// Pass this to `host_audit_log` as `before_id` for the next older page.
    next_before_id: Option<i64>,
}

fn audit_page(
    db: &Db,
    settings: &SettingsDto,
    limit: usize,
    before_id: Option<i64>,
) -> Result<AuditPageDto, String> {
    let Some(event) = current_event(db)? else {
        return Ok(AuditPageDto {
            entries: Vec::new(),
            has_more: false,
            total: 0,
            next_before_id: None,
        });
    };
    // One extra row tells whether an older page exists, with no count query.
    // The repository caps a page at 1000 rows, so the probe fits.
    let limit = limit.clamp(1, 999);
    let mut records = AuditRepo::page(db.conn(), &event.id, limit + 1, before_id)
        .map_err(|error| error.to_string())?;
    let has_more = records.len() > limit;
    records.truncate(limit);
    let next_before_id = records.last().map(|record| record.id);
    let total = AuditRepo::count(db.conn(), &event.id).map_err(|error| error.to_string())?;
    Ok(AuditPageDto {
        entries: audit_entries(db, settings, &event.id, records)?,
        has_more,
        total,
        next_before_id,
    })
}

/// Every entry of the current event. The e2e driver and the tests use it; the
/// audit view loads one page at a time through `audit_page`.
#[cfg_attr(not(feature = "e2e"), allow(dead_code))]
fn audit_log(db: &Db, settings: &SettingsDto) -> Result<Vec<AuditEntryDto>, String> {
    let Some(event) = current_event(db)? else {
        return Ok(Vec::new());
    };
    let records =
        AuditRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    audit_entries(db, settings, &event.id, records)
}

fn audit_entries(
    db: &Db,
    settings: &SettingsDto,
    event_id: &str,
    entries: Vec<AuditRecord>,
) -> Result<Vec<AuditEntryDto>, String> {
    let names: std::collections::HashMap<String, String> =
        ParticipantRepo::list_for_event(db.conn(), event_id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|participant| (participant.user_id, participant.display_name))
            .collect();
    let pack_id = PackRepo::get_for_event(db.conn(), event_id)
        .ok()
        .flatten()
        .map(|pack| pack.id);
    // A queue event has batches, not rounds: its detail rows drop the round.
    let queue_event = EventRepo::get(db.conn(), event_id)
        .ok()
        .flatten()
        .and_then(|event| serde_json::from_str::<EventSettings>(&event.settings_json).ok())
        .is_some_and(|settings| settings.mode == Mode::Queue);
    // A deadline row names its assignment: the track, the holder, and the round.
    let assignment_subjects: std::collections::HashMap<String, String> =
        AssignmentRepo::list_for_event(db.conn(), event_id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|assignment| {
                let name = names
                    .get(&assignment.participant_id)
                    .cloned()
                    .unwrap_or_else(|| assignment.participant_id.clone());
                (
                    assignment.id,
                    format!(
                        "{} · {} (R{})",
                        assignment.track_code,
                        name,
                        assignment.round + 2
                    ),
                )
            })
            .collect();
    Ok(entries
        .into_iter()
        .map(|entry| {
            let detail = serde_json::from_str::<serde_json::Value>(&entry.detail_json)
                .unwrap_or(serde_json::Value::Null);
            let subject = entry
                .subject
                .or_else(|| audit_subject(&entry.detail_json))
                .unwrap_or_default();
            let subject = detail
                .get("assignmentId")
                .and_then(serde_json::Value::as_str)
                .and_then(|id| assignment_subjects.get(id))
                .cloned()
                .or_else(|| {
                    // A skipped turn carries the participant in the detail,
                    // not the assignment. Name the person next to the track.
                    let participant_id = detail
                        .get("participantId")
                        .and_then(serde_json::Value::as_str)?;
                    let name = names.get(participant_id)?;
                    if subject.is_empty()
                        || subject == participant_id
                        || names.values().any(|candidate| candidate == &subject)
                    {
                        Some(name.clone())
                    } else {
                        Some(format!("{subject} · {name}"))
                    }
                })
                .unwrap_or_else(|| readable_subject(&subject, &names, pack_id.as_deref()));
            AuditEntryDto {
                id: format!("audit-{}", entry.id),
                at: format_local_time(entry.at, &settings.timezone),
                at_seconds: entry.at,
                actor: audit_actor(&entry.actor, &names),
                action: audit_action_label(&entry.action),
                subject,
                reason: audit_reason(&entry.detail_json),
                changes: audit_changes(&detail, &settings.timezone, &names),
                details: audit_details(&detail, &settings.timezone, &names, queue_event),
                code: format!("A-{:04}", entry.id),
            }
        })
        .collect())
}

/// The worker stores the offer or skip reason in the audit detail. The host
/// log and the CSV export show it in the Reason column.
fn audit_subject(detail_json: &str) -> Option<String> {
    let detail = serde_json::from_str::<serde_json::Value>(detail_json).ok()?;
    ["trackCode", "track_code", "track"]
        .into_iter()
        .find_map(|key| detail.get(key).and_then(serde_json::Value::as_str))
        .map(str::to_string)
}

/// The background worker acts as the bot. The host knows "Bot", not "worker".
/// A participant is named when the roster knows the display name.
fn audit_actor(actor: &str, names: &std::collections::HashMap<String, String>) -> String {
    match actor {
        "worker" | "engine" | "system" => "Bot".to_string(),
        "host" | "Host" => "Host".to_string(),
        other => names
            .get(other)
            .cloned()
            .unwrap_or_else(|| other.to_string()),
    }
}

/// An audit subject the host can read: a participant name instead of a
/// Discord ID, "Starter pack" instead of the pack ID.
fn readable_subject(
    subject: &str,
    names: &std::collections::HashMap<String, String>,
    pack_id: Option<&str>,
) -> String {
    if let Some(name) = names.get(subject) {
        return name.clone();
    }
    if pack_id == Some(subject) {
        return "Starter pack".to_string();
    }
    subject.to_string()
}

fn audit_reason(detail_json: &str) -> String {
    serde_json::from_str::<serde_json::Value>(detail_json)
        .ok()
        .and_then(|detail| {
            detail
                .get("reason")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default()
}

/// The before and after values of the action, when it changed a value.
fn audit_changes(
    detail: &serde_json::Value,
    timezone: &str,
    names: &std::collections::HashMap<String, String>,
) -> Vec<AuditChangeDto> {
    let mut changes = Vec::new();
    if let Some(list) = detail.get("changes").and_then(serde_json::Value::as_array) {
        for change in list {
            let label = change
                .get("label")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("Value");
            changes.push(AuditChangeDto {
                label: label.to_string(),
                before: audit_value(change.get("before"), timezone),
                after: audit_value(change.get("after"), timezone),
            });
        }
    }
    // Older rows store the moved deadlines as two keys. Read them the same way.
    if changes.is_empty()
        && let (Some(before), Some(after)) =
            (detail.get("oldDeadlineAt"), detail.get("newDeadlineAt"))
    {
        changes.push(AuditChangeDto {
            label: "Deadline".to_string(),
            before: audit_value(Some(before), timezone),
            after: audit_value(Some(after), timezone),
        });
    }
    // A schedule edit records the old and the new holder. Show their names.
    if changes.is_empty()
        && let Some(after) = detail.get("to").and_then(serde_json::Value::as_str)
    {
        let name = |id: &str| {
            names
                .get(id)
                .cloned()
                .unwrap_or_else(|| "Nobody".to_string())
        };
        let before = detail
            .get("from")
            .and_then(serde_json::Value::as_str)
            .filter(|id| !id.is_empty())
            .map(name)
            .unwrap_or_else(|| "Nobody".to_string());
        changes.push(AuditChangeDto {
            label: "Holder".to_string(),
            before,
            after: name(after),
        });
    }
    changes
}

/// The other recorded values, as text. A tooltip never carries information
/// that the detail view does not show (MSW-218).
fn audit_details(
    detail: &serde_json::Value,
    timezone: &str,
    names: &std::collections::HashMap<String, String>,
    queue_event: bool,
) -> Vec<AuditFieldDto> {
    let Some(object) = detail.as_object() else {
        return Vec::new();
    };
    object
        .iter()
        .filter(|(key, value)| {
            !value.is_null()
                && (!queue_event || key.as_str() != "round")
                && !matches!(
                    key.as_str(),
                    "reason"
                        | "subject"
                        | "changes"
                        | "oldDeadlineAt"
                        | "newDeadlineAt"
                        | "from"
                        | "to"
                        | "commitment"
                )
        })
        .map(|(key, value)| {
            let label = audit_label(key);
            // D-077: a person reads as a name, never as a Discord ID.
            let person = matches!(
                key.as_str(),
                "participant" | "participantId" | "participant_id" | "userId" | "user_id"
            );
            let value = value
                .as_str()
                .filter(|_| person)
                .and_then(|id| names.get(id).cloned())
                .unwrap_or_else(|| audit_value(Some(value), timezone));
            AuditFieldDto { label, value }
        })
        .filter(|field| !field.value.is_empty())
        .collect()
}

fn audit_value(value: Option<&serde_json::Value>, timezone: &str) -> String {
    match value {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(serde_json::Value::Bool(flag)) => {
            if *flag {
                "Yes".to_string()
            } else {
                "No".to_string()
            }
        }
        Some(serde_json::Value::Number(number)) => match number.as_i64() {
            // A time is an epoch second. A small number is a count.
            Some(seconds) if seconds >= 1_000_000_000 => format_local_time(seconds, timezone),
            _ => number.to_string(),
        },
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .map(|item| audit_value(Some(item), timezone))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        Some(other) => other.to_string(),
    }
}

/// A key from the detail JSON as a plain label.
fn audit_label(key: &str) -> String {
    let known = match key {
        "assignmentId" => "Assignment",
        "trackCode" => "Track",
        "claimCap" => "Claim cap",
        "hours" => "Extra hours",
        "sha256" => "File hash",
        "size" => "File size",
        "filename" => "File",
        "userId" => "Participant",
        "deadlineAt" => "Deadline",
        "round" => "Round",
        "wave" => "Batch",
        "action" => "Decision",
        "moved" => "Turns moved",
        "announced" => "Posted in the channel",
        "acceptedHoles" => "Empty spots that the host confirmed",
        "kind" => "Kind",
        "key" => "Alert key",
        // Settings rows are stored with their engine keys. Name the unit and
        // the plain word, so the audit never shows a raw field name.
        "round_window_secs" => "Round length (seconds)",
        "final_round_window_secs" => "Final round length (seconds)",
        "claim_window_secs" => "Claim window (seconds)",
        "seed_window_secs" => "Seed window (seconds)",
        "fill_in_window_secs" => "Fill-in window (seconds)",
        "fill_in_claim_window_secs" => "Fill-in claim window (seconds)",
        "max_file_bytes" => "Maximum file size (bytes)",
        // The queue settings keep their stored `async_` keys (D-119).
        "async_wave_offset_secs" => "Batch offset (seconds)",
        "async_release_time" => "Release time",
        "async_expected_songs" => "Expected tracks",
        "async_claims_per_participant" => "Claim cap",
        "pack_id" => "Starter pack",
        "participant_id" => "Participant",
        "fill_ins" => "Fill-ins",
        "fill_in_flow" => "Fill-in flow",
        "handoff_policy" => "Handoff policy",
        "swap_cadence" => "Release cadence",
        "async_late_seeds" => "Late seeds in batch events",
        "reoffer_after_expiry" => "Reoffer after an expired offer",
        "track_format" => "Track format",
        "roundWindowSecs" => "Round length (seconds)",
        "finalRoundWindowSecs" => "Final round length (seconds)",
        "claimWindowSecs" => "Claim window (seconds)",
        "seedWindowSecs" => "Seed window (seconds)",
        "fillInWindowSecs" => "Fill-in window (seconds)",
        "fillInClaimWindowSecs" => "Fill-in claim window (seconds)",
        "maxFileBytes" => "Maximum file size (bytes)",
        "asyncWaveOffsetSecs" => "Batch offset (seconds)",
        "packId" => "Starter pack",
        "participantId" => "Participant",
        "fillIns" => "Fill-ins",
        "fillInFlow" => "Fill-in flow",
        "handoffPolicy" => "Handoff policy",
        "swapCadence" => "Release cadence",
        "asyncLateSeeds" => "Late seeds in batch events",
        "reofferAfterExpiry" => "Reoffer after an expired offer",
        "trackFormat" => "Track format",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    let mut label = String::new();
    for (index, character) in key.chars().enumerate() {
        if character == '_' {
            label.push(' ');
            continue;
        }
        if character.is_uppercase() && index > 0 {
            label.push(' ');
        }
        if label.is_empty() {
            for upper in character.to_uppercase() {
                label.push(upper);
            }
        } else {
            label.push(character);
        }
    }
    label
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
    if !(1..=3650).contains(&settings.retention_days) {
        return Err("retention_days must be between 1 and 3650".to_string());
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The host commands that read the event data. Every other command in this
    /// file opens the gated database, so a second computer's copy refuses it
    /// before it changes anything (MSW-271).
    const READ_ONLY_COMMANDS: &[&str] = &[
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
        let source = include_str!("host.rs");
        let mut readers = Vec::new();
        for block in source.split("#[tauri::command]").skip(1) {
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

    // Proposed scenario (MSW-201, not mapped until the Gherkin is approved):
    // The host adds a file for a participant after the deadline
    #[test]
    fn the_host_command_adds_a_file_and_returns_the_turn_state() {
        let (db, directory) = test_db("host-add-file");
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        let settings = EventSettings {
            round_window_secs: 100,
            final_round_window_secs: 100,
            ..EventSettings::default()
        };
        swap_engine::create_event_with_secret(
            &db,
            "evt-host-add",
            "Host add",
            42,
            &settings,
            Some("0000000000000000000000000000002a"),
            1_000,
        )
        .unwrap();
        MetaRepo::set(db.conn(), "host.current_event", "evt-host-add").unwrap();
        let pack = store.store(b"IMPMtest-pack").unwrap();
        PackRepo::insert(
            db.conn(),
            &PackRecord {
                id: "pack-host-add".to_string(),
                event_id: "evt-host-add".to_string(),
                filename: "pack.zip".to_string(),
                sha256: pack.sha256.clone(),
                size: pack.size,
                storage_path: pack.relative_path.clone(),
                created_at: 1_000,
                locked_at: None,
            },
        )
        .unwrap();
        swap_engine::open_seed_round(&db, "evt-host-add", 100_000, None, 1_000).unwrap();
        for index in 0..2 {
            let mut bytes = b"IMPM".to_vec();
            bytes.resize(64, index as u8);
            swap_engine::join_with_seed(
                &db,
                &store,
                &swap_engine::PassthroughPreparer,
                &swap_engine::JoinRequest {
                    event_id: "evt-host-add",
                    user_id: &format!("user-{index}"),
                    display_name: &format!("User {index}"),
                    timezone: "Europe/Stockholm",
                    max_handoffs: 20,
                    filename: "seed.it",
                    bytes: &bytes,
                },
                1_000,
            )
            .unwrap();
        }
        swap_engine::lock_roster(&db, "evt-host-add", 1_100).unwrap();
        swap_engine::generate_schedule(&db, "evt-host-add", 1_200).unwrap();
        swap_engine::start_event(&db, "evt-host-add", 1_300).unwrap();
        swap_engine::open_round(&db, "evt-host-add", 0, 1_400).unwrap();
        let active = AssignmentRepo::list_active(db.conn(), "evt-host-add").unwrap();
        let holder = active.first().unwrap().clone();
        swap_engine::claim(
            &db,
            &store,
            "evt-host-add",
            &holder.id,
            &holder.participant_id,
            1_400,
        )
        .unwrap();
        let due_at = holder.due_at.unwrap_or(1_400 + 100);
        let path = directory.join("their edit.it");
        let mut bytes = b"IMPM".to_vec();
        bytes.resize(64, 200);
        fs::write(&path, &bytes).unwrap();

        let turn = add_file_for_participant(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            "evt-host-add",
            &holder.participant_id,
            path.to_str().unwrap(),
            due_at + 500,
        )
        .unwrap();
        assert_eq!(turn.state, "submitted");
        assert_eq!(turn.version, 2);
        assert_eq!(turn.track_code, holder.track_code);
        assert!(turn.late_added_by_host, "the add is late");
        assert_eq!(turn.due_at, Some(due_at), "the deadline stays");
        assert_eq!(turn.submitted_at, Some(due_at + 500));

        // The person row carries a live turn for the fallback control; a
        // submitted turn is resolved, so the row holds none.
        let rows = people_data(&db).unwrap().rows;
        let row = rows
            .iter()
            .find(|row| row.id == holder.participant_id)
            .expect("the participant row");
        assert!(row.holding.is_none(), "a submitted turn is not held");
        assert!(row.submitted.is_some(), "a submitted turn is replaceable");

        // The host may replace the file while the track is still in hand.
        let mut replacement = b"IMPM".to_vec();
        replacement.resize(80, 201);
        let replacement_path = directory.join("replacement.it");
        fs::write(&replacement_path, &replacement).unwrap();
        let replaced = add_file_for_participant(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            "evt-host-add",
            &holder.participant_id,
            replacement_path.to_str().unwrap(),
            due_at + 550,
        )
        .unwrap();
        assert_eq!(replaced.version, 3);

        // A person with no turn is refused with a plain reason.
        let reason = add_file_for_participant(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            "evt-host-add",
            "user-unknown",
            path.to_str().unwrap(),
            due_at + 600,
        )
        .unwrap_err();
        assert_eq!(reason, "That person has no turn to add a file to.");
    }

    // Proposed scenario (MSW-201, not mapped until the Gherkin is approved):
    // The host cannot add a file when the person has no turn
    #[test]
    fn the_host_command_names_an_unreadable_file() {
        let (db, directory) = test_db("host-add-refusal");
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        let reason = add_file_for_participant(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            "evt-missing",
            "user-1",
            directory.join("gone.it").to_str().unwrap(),
            2_000,
        )
        .unwrap_err();
        assert_eq!(reason, "That file cannot be read. Choose the file again.");
    }
    #[test]
    fn the_audit_log_names_the_bot_and_readable_subjects() {
        let names = std::collections::HashMap::from([
            ("284019376583657203".to_string(), "Mira".to_string()),
            ("u-2".to_string(), "Kwame".to_string()),
        ]);
        assert_eq!(audit_actor("worker", &names), "Bot");
        assert_eq!(audit_actor("Host", &names), "Host");
        assert_eq!(audit_actor("host", &names), "Host");
        // A participant action is named, not called "Bot".
        assert_eq!(audit_actor("u-2", &names), "Kwame");
        assert_eq!(audit_actor("Participant", &names), "Participant");
        assert_eq!(readable_subject("284019376583657203", &names, None), "Mira");
        assert_eq!(
            readable_subject("p2ca5cdf90a43e080", &names, Some("p2ca5cdf90a43e080")),
            "Starter pack"
        );
        assert_eq!(readable_subject("SCZ7MH", &names, None), "SCZ7MH");
    }

    #[test]
    fn a_low_claim_cap_reads_as_a_plain_next_step() {
        let copy = plan_error_copy(&EngineError::InsufficientHandoffs {
            participant: "Kwame".to_string(),
            allowed: 3,
            required: 11,
        });
        assert_eq!(
            copy,
            "Kwame's claim cap is 3, but full coverage needs 11 editing rounds from everyone. Raise Kwame's claim cap in Participants, or set Participation to Cap-limited in Event setup."
        );
        assert!(!copy.contains("handoff"));
    }

    #[test]
    fn audit_details_name_the_person_and_drop_the_queue_round() {
        // R1 #9 / D-077: a detail row never shows a Discord ID, and a queue
        // event has batches, not rounds.
        let names = std::collections::HashMap::from([(
            "284019376583657203".to_string(),
            "Noor".to_string(),
        )]);
        let detail = serde_json::json!({
            "participantId": "284019376583657203",
            "round": 0,
        });
        let queue = audit_details(&detail, "UTC", &names, true);
        assert!(
            queue
                .iter()
                .any(|field| field.label == "Participant" && field.value == "Noor")
        );
        assert!(!queue.iter().any(|field| field.label == "Round"));
        let rounds = audit_details(&detail, "UTC", &names, false);
        assert!(rounds.iter().any(|field| field.label == "Round"));
        assert!(!rounds.iter().any(|field| field.value.contains("2840193")));
    }

    #[test]
    fn a_reveal_blocker_is_one_line_with_the_exact_turn() {
        assert_eq!(
            blocker_message(
                &Mode::Classic,
                12,
                "Mira's seed",
                Some("Midnight Draft"),
                "Ana",
                false
            ),
            "Round 12, Midnight Draft (Mira's seed): no final file from Ana."
        );
        assert_eq!(
            blocker_message(&Mode::Classic, 2, "Mira's seed", None, "Ana", true),
            "Round 2, Mira's seed: the offer expired."
        );
        assert_eq!(
            blocker_message(&Mode::Queue, 2, "Mira's seed", None, "Ana", true),
            "Batch 1, Mira's seed: the offer expired."
        );
        assert_eq!(unopened_label(4, 12), "Rounds 4 to 12 have not opened yet.");
        assert_eq!(unopened_label(12, 12), "Round 12 has not opened yet.");
    }

    #[test]
    fn plan_gaps_count_tracks_not_people() {
        // 11 exchange rounds, 12 tracks, 2 fill-ins on the roster: full plan.
        assert_eq!(plan_gaps(11, 12, 132), 0);
        assert_eq!(plan_gaps(11, 12, 130), 2);
    }

    #[test]
    fn the_reveal_estimate_recomputes_from_the_current_phase() {
        let day = 86_400;
        // 11 exchange rounds: 10 normal windows and one final window.
        let span = 10 * day + 2 * day;
        assert_eq!(
            reveal_estimate("seed-complete", 1_000, 0, 11, None, None, day, 2 * day,),
            Some(1_000 + span)
        );
        assert_eq!(
            reveal_estimate(
                "exchange-round",
                1_000,
                3,
                11,
                Some(5_000),
                None,
                day,
                2 * day,
            ),
            Some(5_000 + 10 * day)
        );
        assert_eq!(
            reveal_estimate("between-rounds", 1_000, 3, 11, None, None, day, 2 * day,),
            Some(1_000 + 10 * day)
        );
        assert_eq!(
            reveal_estimate("paused", 1_000, 3, 11, Some(5_000), None, day, 2 * day),
            None
        );
    }

    #[test]
    fn the_phase_names_the_gap_after_the_seed_round() {
        assert_eq!(
            event_phase(EventState::ScheduleReview, false, true, 0, 11, false),
            ("seed-complete", Some(2))
        );
        assert_eq!(
            event_phase(EventState::Active, false, true, 0, 11, false),
            ("between-rounds", Some(2))
        );
        assert_eq!(
            event_phase(EventState::Active, false, true, 2, 11, true),
            ("exchange-round", None)
        );
        assert_eq!(
            event_phase(EventState::Active, false, true, 11, 11, false),
            ("rounds-complete", None)
        );
        assert_eq!(
            event_phase(EventState::Signup, true, true, 0, 5, false),
            ("seed-round", None)
        );
        assert_eq!(
            event_phase(EventState::Draft, false, false, 0, 0, false),
            ("setup", None)
        );
    }

    // MSW-113: the phase label says Paused whether a round is open or not.
    #[test]
    fn the_phase_says_paused_for_a_paused_event() {
        assert_eq!(
            event_phase(EventState::Paused, true, true, 0, 5, true),
            ("paused", None)
        );
        assert_eq!(
            event_phase(EventState::Paused, false, true, 2, 11, true),
            ("paused", None)
        );
    }

    fn person(id: &str, role: Role, membership: Membership) -> swap_db::ParticipantRecord {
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

    #[test]
    fn fill_in_volunteers_never_need_a_seed() {
        let people = vec![
            person("a", Role::Participant, Membership::Seeded),
            person("b", Role::Participant, Membership::SignedUp),
            person("c", Role::FillIn, Membership::SignedUp),
            person("d", Role::Participant, Membership::Left),
        ];
        let tracks = vec![swap_db::TrackRecord {
            event_id: "e".to_string(),
            code: "SAAAAA".to_string(),
            owner_id: "a".to_string(),
            state: swap_core::TrackState::Seeded,
            created_at: 0,
        }];
        assert_eq!(missing_seed_count(&people, &tracks), 1);
        assert_eq!(active_seeders(&people), 1);
    }

    #[test]
    fn people_status_and_role_names() {
        use swap_core::Readiness;
        assert_eq!(person_role(Role::Participant), "Participant");
        assert_eq!(person_role(Role::FillIn), "Fill-in");
        assert_eq!(
            person_status(Membership::Removed, Readiness::Ready),
            "Removed"
        );
        assert_eq!(person_status(Membership::Left, Readiness::Ready), "Left");
        assert_eq!(
            person_status(Membership::Active, Readiness::Paused),
            "Paused"
        );
        assert_eq!(person_status(Membership::Active, Readiness::Ready), "Ready");
    }

    #[test]
    fn live_exchange_rounds_never_exceed_seeds_minus_one() {
        assert_eq!(live_exchange_rounds(6, None), 5);
        assert_eq!(live_exchange_rounds(6, Some(3)), 3);
        assert_eq!(live_exchange_rounds(6, Some(8)), 5);
        assert_eq!(live_exchange_rounds(1, None), 0);
        assert_eq!(live_exchange_rounds(0, Some(4)), 0);
    }
    use swap_db::PackRecord;

    #[test]
    fn the_default_settings_are_valid() {
        validate_settings(&SettingsDto::default()).unwrap();
    }

    #[test]
    fn bad_settings_are_refused() {
        let invalid_retention = SettingsDto {
            retention_days: 0,
            ..SettingsDto::default()
        };
        assert!(validate_settings(&invalid_retention).is_err());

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

    #[test]
    fn the_bot_health_uses_the_gateway_state() {
        let settings = SettingsDto {
            bot_configured: true,
            ..SettingsDto::default()
        };
        let online = swap_discord::GatewayHealth {
            state: swap_discord::GatewayState::Online,
            attempt: 0,
            last_error: None,
            connected_at: Some(1_700_000_000),
            last_event_at: None,
            handler_errors: 0,
        };
        assert_eq!(bot_health(&settings, true, Some(&online)).status, "Online");
        let reconnecting = swap_discord::GatewayHealth {
            state: swap_discord::GatewayState::Reconnecting,
            attempt: 3,
            last_error: Some("Discord timed out".to_string()),
            connected_at: None,
            last_event_at: None,
            handler_errors: 0,
        };
        let dto = bot_health(&settings, true, Some(&reconnecting));
        assert_eq!(dto.status, "Reconnecting");
        assert_eq!(dto.detail, "Discord timed out");
        assert_eq!(bot_health(&settings, true, None).status, "Offline");
    }

    // scenario: The bot token is never shown again
    #[test]
    fn the_settings_payload_has_no_secret_field() {
        let json = serde_json::to_string(&SettingsDto::default()).unwrap();
        assert!(json.contains("\"botConfigured\""));
        assert!(json.contains("\"retentionDays\""));
        assert!(json.contains("\"tokenStorage\""));
        assert!(!json.contains("\"token\""));
        assert!(!json.contains("secret"));
    }

    // MSW-105: the people preview is built from a participant-safe turn.
    // TODO(MSW-105): map to a scenario when the Gherkin is approved.
    #[test]
    fn the_people_preview_dto_json_is_unchanged_by_the_participant_wrapper() {
        let turn = swap_core::anonymity::Participant::of(swap_core::HeldTurn {
            track_code: "S7F3A".to_string(),
            round_no: 2,
            status: AssignmentStatus::Claimed,
            due_at: Some(1_764_412_800),
            late_added_by_host: false,
        });
        let dto = HoldingDto {
            track_code: turn.track_code.clone(),
            round_no: turn.round_no,
            state: assignment_state_label(turn.status).to_string(),
            due_at: turn.due_at,
            late_added_by_host: turn.late_added_by_host,
        };
        assert_eq!(
            serde_json::to_string(&dto).unwrap(),
            r#"{"trackCode":"S7F3A","roundNo":2,"state":"claimed","dueAt":1764412800,"lateAddedByHost":false}"#
        );
    }

    // scenario: File bytes never cross the IPC boundary
    #[test]
    fn the_reveal_version_dto_carries_only_an_opaque_file_id() {
        let dto = RevealShowVersionDto {
            version: 2,
            holder_id: "u1".to_string(),
            holder_name: "Mira".to_string(),
            role: "edit".to_string(),
            round: Some(1),
            file_id: "00112233445566778899aabbccddeeff".to_string(),
            extension: "it".to_string(),
            created_at: 1_700_000_000,
            playable: true,
            final_version: false,
            extra_material: false,
            summary: Some(swap_engine::ChangeSummary {
                length: Some("3:04".to_string()),
                change: Some("1 sample added".to_string()),
                new_names: vec!["Riser".to_string()],
                summarised: true,
            }),
        };
        let json = serde_json::to_value(&dto).unwrap();
        let object = json.as_object().unwrap();

        assert_eq!(object["fileId"], "00112233445566778899aabbccddeeff");
        // The summary is words and names, never bytes or a path.
        assert_eq!(object["summary"]["newNames"][0], "Riser");
        assert_eq!(object["summary"]["length"], "3:04");
        for forbidden in [
            "bytes",
            "storagePath",
            "storage_path",
            "sha256",
            "path",
            "url",
        ] {
            assert!(!object.contains_key(forbidden), "{forbidden}: {json}");
        }
        let encoded = json.to_string();
        assert!(!encoded.contains("/home"), "{encoded}");
        assert!(!encoded.contains("files/"), "{encoded}");
    }

    fn test_db(name: &str) -> (Db, PathBuf) {
        let directory = std::env::temp_dir().join(format!("monsquaz-{name}-{}", now_nanos()));
        fs::create_dir_all(&directory).unwrap();
        let db = Db::open(directory.join("test.db")).unwrap();
        (db, directory)
    }

    fn pack_event(name: &str, _pack_type: &str, _required: bool) -> (Db, PathBuf, EventRecord) {
        let (db, directory) = test_db(name);
        let summary = create_host_event(
            &db,
            EventDraftDto {
                name: "Pack errors".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let event = EventRepo::get(db.conn(), &summary.id).unwrap().unwrap();
        (db, directory, event)
    }

    #[test]
    fn a_large_pack_error_names_the_size_the_limit_and_a_smaller_file() {
        let (_, _, event) = pack_event("pack-too-large", "Module template + samples", true);
        let text = pack_upload_error(
            EngineError::File(swap_files::FileError::TooLarge {
                size: 24 * 1024 * 1024,
                max: 20 * 1024 * 1024,
            }),
            &event,
        );
        assert!(text.starts_with(CODE_PACK_TOO_LARGE), "{text}");
        assert!(
            text.contains("The file is 24 MB and the limit is 20 MB"),
            "{text}"
        );
        assert!(text.contains("choose a smaller one"), "{text}");
        assert!(!text.contains('/'), "the sentence has no path: {text}");
    }

    #[test]
    fn a_wrong_kind_error_names_the_accepted_kinds() {
        let (_, _, event) = pack_event("pack-wrong-kind", "Module template + samples", true);
        let text = pack_upload_error(
            EngineError::PackTypeRejected {
                extension: "pdf".to_string(),
            },
            &event,
        );
        assert!(text.starts_with(CODE_PACK_TYPE), "{text}");
        assert!(
            text.contains("a module, a zip, or one .wav/.flac/.mp3/.ogg file"),
            "{text}"
        );
        assert!(text.contains("not a .pdf file"), "{text}");
    }

    #[test]
    fn a_zip_with_two_formats_names_both_formats() {
        let (_, _, event) = pack_event("pack-two-formats", "Module template + samples", true);
        let text = pack_upload_error(
            EngineError::PackTwoFormats {
                first: "mod".to_string(),
                second: "xm".to_string(),
            },
            &event,
        );
        assert!(text.starts_with(CODE_PACK_TWO_FORMATS), "{text}");
        assert!(text.contains("a .mod module and a .xm module"), "{text}");
        assert!(text.contains("keep one format"), "{text}");
    }

    #[test]
    fn a_locked_pack_error_names_the_time_and_the_pack_that_stays() {
        let (_, _, event) = pack_event("pack-locked", "Module template + samples", true);
        let text = pack_upload_error(
            EngineError::PackLocked {
                locked_at: 1_700_000_000,
            },
            &event,
        );
        assert!(text.starts_with(CODE_PACK_LOCKED), "{text}");
        assert!(text.contains("locked on 14 Nov, 23:13"), "{text}");
        assert!(text.contains("this event keeps it"), "{text}");
        assert!(text.contains("use a new event"), "{text}");
    }

    #[test]
    fn a_pack_after_the_seed_round_opens_names_where_to_change_it() {
        let (_, _, event) = pack_event("pack-seed-open", "Module template + samples", true);
        let text = pack_upload_error(EngineError::PackSeedRoundOpen, &event);
        assert!(text.starts_with(CODE_PACK_SEED_OPEN), "{text}");
        assert!(text.contains("Joining has already opened"), "{text}");
        assert!(text.contains("use a new event"), "{text}");
    }

    #[test]
    fn an_empty_pack_error_names_the_empty_file() {
        let (_, _, event) = pack_event("pack-empty", "Module template + samples", true);
        let text = pack_upload_error(EngineError::File(swap_files::FileError::Empty), &event);
        assert!(text.starts_with(CODE_PACK_EMPTY), "{text}");
        assert!(text.contains("The file is empty"), "{text}");
        assert!(text.contains("choose a file"), "{text}");
    }

    #[test]
    fn an_unreadable_pack_error_names_the_zip() {
        let (_, _, event) = pack_event("pack-unreadable", "Module template + samples", true);
        let text = pack_upload_error(EngineError::PackZipUnreadable, &event);
        assert!(text.starts_with(CODE_PACK_UNREADABLE), "{text}");
        assert!(text.contains("zip cannot be opened"), "{text}");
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

    fn seed_person(db: &Db, event_id: &str, id: &str, name: &str) {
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

    fn seed_track(db: &Db, event_id: &str, code: &str, owner: &str) {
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

    // MSW-213: an expired turn keeps the round open, and the reveal names
    // that exact turn until the host passes it.
    #[test]
    fn an_expired_turn_keeps_the_round_open_and_the_reveal_names_it() {
        let (db, directory) = test_db("unresolved-round");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Finishable".to_string(),
                rounds: Some(1),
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
        swap_engine::start_event(&db, &event_id, now + 2).unwrap();
        let opened = open_round(&db, &event_id, 0, now + 3).unwrap();
        assert_eq!(opened.offers, 3);

        let assignment = AssignmentRepo::list_active(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .next()
            .expect("the round opens with offers");
        let due = assignment
            .claim_deadline_at
            .or(assignment.due_at)
            .unwrap_or(now + 3);
        swap_engine::expire_offer(&db, &event_id, &assignment.id, due).unwrap();

        // The round does not report complete, and no next action offers the
        // next round while the turn is unresolved.
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let summary = mission.event.as_ref().unwrap();
        assert_eq!(summary.phase, "exchange-round");
        assert_eq!(summary.round, 2);
        assert!(mission.next_action.is_none());
        assert_eq!(mission.rounds[1].state, "current");

        // The reveal names the live turn and carries the link target. The
        // expired turn is stranded, so it no longer blocks (MSW-253).
        let blockers = publish_blockers(
            &db,
            &event_id,
            &std::collections::HashMap::new(),
            &Mode::Classic,
        )
        .unwrap();
        let live = AssignmentRepo::list_active(db.conn(), &event_id).unwrap();
        let live_turn = live.first().expect("one offer is still live");
        let turn = blockers
            .iter()
            .find(|blocker| blocker.track_code.as_deref() == Some(live_turn.track_code.as_str()))
            .expect("the reveal names the blocking turn");
        assert_eq!(turn.round_no, Some(2));
        assert!(turn.message.contains("no final file"), "{}", turn.message);
        assert!(
            blockers.iter().all(
                |blocker| blocker.track_code.as_deref() != Some(assignment.track_code.as_str())
            ),
            "a stranded turn does not block the reveal"
        );
        // One line per blocker: the fix is the queue action, not a sentence.
        assert!(turn.message.ends_with('.'));

        // The host expires each offer. Nobody can take an empty track, so
        // every turn is stranded and the reveal is the next step, without a
        // separate pass first (MSW-253).
        for active in AssignmentRepo::list_active(db.conn(), &event_id).unwrap() {
            let deadline = active.claim_deadline_at.or(active.due_at).unwrap_or(due);
            swap_engine::expire_offer(&db, &event_id, &active.id, deadline).unwrap();
        }
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let summary = mission.event.as_ref().unwrap();
        assert_eq!(summary.phase, "rounds-complete");
        assert!(matches!(
            mission
                .next_action
                .as_ref()
                .map(|action| action.action_label.as_str()),
            Some("Reveal event") | Some("Map the reveal channel")
        ));
        assert_eq!(mission.unresolved.len(), 3);
        assert!(mission.unresolved.iter().all(|turn| turn.pass_only));
        // The reveal names none of them: the reveal passes them unchanged.
        let blockers = publish_blockers(
            &db,
            &event_id,
            &std::collections::HashMap::new(),
            &Mode::Classic,
        )
        .unwrap();
        assert!(
            blockers.is_empty(),
            "a stranded turn does not block the reveal: {blockers:?}"
        );

        // The host passes each track from the card. Every turn is resolved,
        // and the reveal names none of them.
        for turn in swap_engine::unresolved_turns(&db, &event_id, 0).unwrap() {
            pass_fill_in_unchanged(&db, &event_id, &turn.track_code, turn.round, due + 1).unwrap();
        }
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let summary = mission.event.as_ref().unwrap();
        assert_eq!(summary.phase, "rounds-complete");
        assert!(mission.unresolved.is_empty());
        // The passed slots stay off the mission queue after the pass.
        assert_eq!(mission.passed_turns.len(), 3);
        assert!(
            mission.passed_turns.iter().all(|turn| turn.round == 2),
            "every pass belongs to the open round"
        );
        let blockers = publish_blockers(
            &db,
            &event_id,
            &std::collections::HashMap::new(),
            &Mode::Classic,
        )
        .unwrap();
        assert!(
            blockers.iter().all(
                |blocker| blocker.track_code.as_deref() != Some(assignment.track_code.as_str())
            )
        );

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    /// D-051: the host marks a person as left and later asks them back.
    #[test]
    fn the_host_marks_a_person_as_left_and_asks_them_back() {
        let (db, _directory) = test_db("leave-and-restore");
        let draft = EventDraftDto {
            name: "Leave Rotation".to_string(),
            ..default_draft()
        };
        let created = create_host_event(&db, draft).unwrap();
        seed_person(&db, &created.id, "u-alice", "Alice");
        seed_person(&db, &created.id, "u-bob", "Bob");

        let left = mark_participant_left(&db, "u-alice").unwrap();
        assert_eq!(left.rows[0].status, "Left");
        assert!(!left.rows[0].restore_pending);
        assert!(mark_participant_left(&db, "u-alice").is_err());

        let asked = restore_participant(&db, "u-alice").unwrap();
        assert_eq!(asked.rows[0].status, "Left");
        assert!(asked.rows[0].restore_pending);
        assert!(restore_participant(&db, "u-bob").is_err());

        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert!(
            entries
                .iter()
                .any(|entry| entry.action == "Restore requested")
        );
        assert!(
            entries
                .iter()
                .any(|entry| entry.action == "Participant left")
        );
    }

    // D-119: the audit names a stored `async_` key in queue words.
    #[test]
    fn the_audit_names_the_stored_queue_keys_without_async() {
        for key in [
            "async_wave_offset_secs",
            "async_release_time",
            "async_expected_songs",
            "async_claims_per_participant",
        ] {
            let label = audit_label(key);
            assert!(!label.to_lowercase().contains("async"), "{key}: {label}");
        }
    }

    #[test]
    fn the_queue_settings_round_trip_through_the_host_dto() {
        let (db, _directory) = test_db("queue-expiry-settings");
        let draft = EventDraftDto {
            name: "Queue Settings".to_string(),
            mode: "Queue".to_string(),
            host_timezone: "America/New_York".to_string(),
            claim_reminder_hours: Some(6),
            queue_release_time: "21:30".to_string(),
            ..default_draft()
        };
        let created = create_host_event(&db, draft).unwrap();
        let event = EventRepo::get(db.conn(), &created.id).unwrap().unwrap();
        let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap();
        assert_eq!(settings.host_timezone.as_deref(), Some("America/New_York"));
        assert_eq!(settings.claim_reminder_secs, Some(6 * 3_600));

        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert_eq!(setup.draft.host_timezone, "America/New_York");
        assert_eq!(setup.draft.claim_reminder_hours, Some(6));

        let bad = EventDraftDto {
            name: "Bad Reminder".to_string(),
            mode: "Queue".to_string(),
            claim_window_hours: 6,
            claim_reminder_hours: Some(6),
            ..default_draft()
        };
        assert!(create_host_event(&db, bad).is_err());
    }

    #[test]
    fn the_setup_reports_the_exchange_rounds_that_cannot_be_dropped() {
        let (db, _directory) = test_db("setup-min-rounds");
        create_host_event(
            &db,
            EventDraftDto {
                name: "Rounds Floor".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        assert_eq!(
            setup_data(&db, "Europe/Stockholm")
                .unwrap()
                .min_exchange_rounds,
            0
        );

        let event = current_event(&db).unwrap().unwrap();
        PlanRepo::insert(
            db.conn(),
            &swap_db::PlanRecord {
                event_id: event.id.clone(),
                version: 1,
                seed: 7,
                rounds: 1,
                settings_json: "{}".to_string(),
                committed_at: 100,
                reason: None,
            },
        )
        .unwrap();
        assert_eq!(
            setup_data(&db, "Europe/Stockholm")
                .unwrap()
                .min_exchange_rounds,
            1
        );

        // Two rounds already opened: the plan may say 1, the floor is 2.
        for (round_no, status, closed_at) in [
            (2, RoundStatus::Open, None),
            (3, RoundStatus::Closed, Some(150)),
        ] {
            RoundRepo::insert(
                db.conn(),
                &swap_db::EventRoundRecord {
                    event_id: event.id.clone(),
                    round_no,
                    kind: RoundKind::Exchange,
                    status,
                    opened_at: Some(100),
                    closed_at,
                    deadline_at: Some(200),
                    original_deadline_at: Some(200),
                    final_round: false,
                    deadline_moves: 0,
                },
            )
            .unwrap();
        }
        assert_eq!(
            setup_data(&db, "Europe/Stockholm")
                .unwrap()
                .min_exchange_rounds,
            2
        );
    }

    #[test]
    fn the_setup_saves_the_current_event_and_never_creates_another() {
        let (db, directory) = test_db("setup-save");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert!(!setup.locked);
        assert_eq!(setup.locked_when, None);
        assert!(setup.editable.contains(&"rounds".to_string()));

        let saved = update_host_event(
            &db,
            EventDraftDto {
                name: "Spring Swap".to_string(),
                rounds: Some(4),
                ..default_draft()
            },
            "Europe/Stockholm",
        )
        .unwrap();

        assert_eq!(saved.notice, None);
        assert_eq!(saved.draft.name, "Spring Swap");
        assert_eq!(saved.draft.rounds, Some(4));
        assert_eq!(saved.event.map(|event| event.id), Some(created.id.clone()));
        let count: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1, "a save never creates a second event");
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_setup_reports_the_lock_and_the_editable_fields() {
        let (db, directory) = test_db("setup-locked");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        EventRepo::set_state(
            db.conn(),
            &created.id,
            swap_core::EventState::ScheduleReview,
            100,
        )
        .unwrap();

        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert!(setup.locked);
        assert_eq!(
            setup.locked_when.as_deref(),
            Some("after the participants are fixed")
        );
        assert_eq!(
            setup.editable,
            vec!["round_length", "extension_policy", "auto_skip"]
        );

        let error = update_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                rounds: Some(4),
                ..default_draft()
            },
            "Europe/Stockholm",
        )
        .unwrap_err();
        assert_eq!(
            error,
            "The rounds cannot change after the participants are fixed."
        );
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_setup_after_lock_saves_the_round_length() {
        let (db, directory) = test_db("setup-locked-save");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        EventRepo::set_state(db.conn(), &created.id, swap_core::EventState::Active, 100).unwrap();

        let saved = update_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                round_window_hours: 36,
                ..default_draft()
            },
            "Europe/Stockholm",
        )
        .unwrap();

        assert_eq!(saved.draft.round_window_hours, 36);
        assert!(saved.locked);
        let entries = AuditRepo::list_for_event(db.conn(), &created.id).unwrap();
        let change = entries
            .iter()
            .find(|entry| entry.action == "Round length changed")
            .unwrap_or_else(|| panic!("{entries:?}"));
        assert_eq!(change.subject.as_deref(), Some("R2"));
        let detail: serde_json::Value = serde_json::from_str(&change.detail_json).unwrap();
        assert_eq!(detail["oldSecs"], 24 * 3_600);
        assert_eq!(detail["newSecs"], 36 * 3_600);
        assert_eq!(detail["reason"], "group_needs_time");
        assert!(entries.iter().all(|entry| entry.actor == "Host"));
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_setup_names_the_round_length_bound_and_the_round_it_starts_from() {
        let (db, directory) = test_db("setup-round-bound");
        create_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert_eq!(setup.round_length_min_hours, 24);
        assert_eq!(setup.round_length_max_hours, 336);
        assert_eq!(setup.round_length_from_round, Some(2));
        assert_eq!(setup.round_length_locked_reason, None);
        assert!(setup.draft.round_length_reason == "group_needs_time");

        // Once every round is open, the control stays but names the reason.
        let event = current_event(&db).unwrap().unwrap();
        EventRepo::set_state(db.conn(), &event.id, swap_core::EventState::Active, 100).unwrap();
        RoundRepo::insert(
            db.conn(),
            &swap_db::EventRoundRecord {
                event_id: event.id.clone(),
                round_no: 2,
                kind: RoundKind::Exchange,
                status: RoundStatus::Open,
                opened_at: Some(100),
                closed_at: None,
                deadline_at: None,
                original_deadline_at: None,
                final_round: true,
                deadline_moves: 0,
            },
        )
        .unwrap();
        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert!(!setup.editable.contains(&"round_length".to_string()));
        assert_eq!(setup.round_length_from_round, None);
        assert_eq!(
            setup.round_length_locked_reason.as_deref(),
            Some("Every round is open or closed, so the round length stays.")
        );

        // A revealed event hides the change card, so it names no reason.
        EventRepo::set_state(db.conn(), &event.id, swap_core::EventState::Reveal, 100).unwrap();
        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert!(setup.editable.is_empty());
        assert_eq!(setup.round_length_from_round, None);
        assert_eq!(setup.round_length_locked_reason, None);
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: A classic event ignores the queue claim reminder
    #[test]
    fn a_classic_event_ignores_a_stale_invalid_reminder() {
        let (db, directory) = test_db("classic-reminder");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Classic Reminder".to_string(),
                claim_window_hours: 6,
                claim_reminder_hours: Some(6),
                ..default_draft()
            },
        )
        .unwrap();
        let event = EventRepo::get(db.conn(), &created.id).unwrap().unwrap();
        let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap();
        assert_eq!(settings.mode, Mode::Classic);
        assert_eq!(settings.claim_reminder_secs, None);

        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert_eq!(setup.draft.claim_reminder_hours, None);

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The audit log shows the offer reason
    #[test]
    fn the_audit_log_shows_the_offer_reason() {
        let (db, directory) = test_db("audit-reason");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Audit Reason".to_string(),
                mode: "Queue".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        AuditRepo::insert(
            db.conn(),
            &created.id,
            100,
            "worker",
            "Async offer",
            Some("T01"),
            &serde_json::json!({
                "round": 0,
                "trackCode": "T01",
                "participantId": "u-01",
                "reason": "re-offer as a last resort",
            })
            .to_string(),
        )
        .unwrap();

        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        let entry = entries
            .iter()
            .find(|entry| entry.action == "Queue offer")
            .expect("the audit row is shown to the host");
        assert_eq!(entry.reason, "re-offer as a last resort");

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: An old event uses UTC for the release
    #[test]
    fn a_pre_014_queue_event_uses_the_utc_release_anchor() {
        let (db, _directory) = test_db("old-queue-event");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Old Queue".to_string(),
                mode: "Queue".to_string(),
                host_timezone: "Europe/Stockholm".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let old_json = serde_json::json!({
            "mode": "async",
            "claim_window_secs": 21_600
        })
        .to_string();
        db.conn()
            .execute(
                "UPDATE events SET settings_json = ?1 WHERE id = ?2",
                [old_json.as_str(), created.id.as_str()],
            )
            .unwrap();

        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert_eq!(setup.draft.host_timezone, "UTC");
        assert_eq!(setup.draft.claim_reminder_hours, None);
        let release = next_queue_release(&db, &created.id, 1_768_435_200).unwrap();
        assert_eq!(release.next_wave, 1);
        assert_eq!(
            release.next_at, 1_768_500_000,
            "the first batch is 18:00 UTC on 15 January 2026"
        );
    }

    // scenario: Rotate both is refused
    #[test]
    fn rotate_both_is_refused_and_the_event_keeps_its_rotation() {
        let (db, directory) = test_db("rotate-both");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Groups".to_string(),
                group_count: 2,
                group_size: 5,
                rotation: "Track pools".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        assert_eq!(created.rotation, "Track pools");
        let error = create_host_event(
            &db,
            EventDraftDto {
                name: "Groups again".to_string(),
                group_count: 2,
                group_size: 5,
                rotation: "Both".to_string(),
                ..default_draft()
            },
        )
        .unwrap_err();
        assert!(error.contains("rotation"), "{error}");
        let current = current_event(&db).unwrap().unwrap();
        assert_eq!(current.id, created.id);
        assert_eq!(summary(&db, &current).unwrap().rotation, "Track pools");
        let _ = fs::remove_dir_all(directory);
    }

    /// MSW-218: every audited action writes a subject and a reason, and a
    /// changed value writes its before and after values.
    #[test]
    fn every_audited_action_records_what_and_why() {
        let (db, directory) = test_db("audit-text");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Audit Text".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        seed_person(&db, &created.id, "u-alice", "Alice");
        seed_track(&db, &created.id, "A1", "u-alice");
        let now = now_secs();
        extend_seed_deadline(&db, &created.id, now + 8 * 86_400, now).unwrap();
        swap_engine::preferences::set_participant_tracks(&db, &created.id, "u-alice", 3, now)
            .unwrap();
        set_participant_paused(&db, "u-alice", true).unwrap();
        set_participant_paused(&db, "u-alice", false).unwrap();

        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert!(entries.len() >= 6, "{} entries", entries.len());
        for entry in &entries {
            assert!(
                !entry.subject.trim().is_empty(),
                "{} has no subject",
                entry.action
            );
            assert!(
                !entry.reason.trim().is_empty(),
                "{} has no reason",
                entry.action
            );
        }
        let moved = entries
            .iter()
            .find(|entry| entry.action == "Seed deadline moved")
            .expect("the deadline move is audited");
        assert_eq!(moved.changes.len(), 1);
        assert_eq!(moved.changes[0].label, "Deadline");
        assert_ne!(moved.changes[0].before, moved.changes[0].after);
        assert!(!moved.changes[0].before.is_empty());
        let cap = entries
            .iter()
            .find(|entry| entry.action == "Claim cap set")
            .expect("the claim cap is audited");
        assert_eq!(cap.changes[0].label, "Claim cap");
        assert_ne!(cap.changes[0].before, cap.changes[0].after);
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn the_setup_people_and_plan_commands_read_the_same_event() {
        let (db, directory) = test_db("event-round-trip");
        let draft = EventDraftDto {
            name: "Test Rotation".to_string(),
            rounds: Some(2),
            group_count: 2,
            group_size: 2,
            ..default_draft()
        };
        let created = create_host_event(&db, draft).unwrap();
        assert_eq!(created.name, "Test Rotation");
        // No seeds yet: the cap of 2 is not a plan.
        assert_eq!(created.exchange_cap, Some(2));
        assert_eq!(created.exchange_rounds, 0);

        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert!(!setup.first_run);
        assert_eq!(setup.event.as_ref().unwrap().name, "Test Rotation");
        assert_eq!(setup.draft.name, "Test Rotation");

        let people = people_data(&db).unwrap();
        assert_eq!(people.event.as_ref().unwrap().name, "Test Rotation");
        assert!(people.rows.is_empty());

        let plan = plan_data(&db).unwrap();
        assert_eq!(plan.status, "No plan");
        assert_eq!(plan.exchange_rounds, 0);
        assert_eq!(plan.tracks, 0);

        seed_person(&db, &created.id, "u-alice", "Alice");
        seed_person(&db, &created.id, "u-bob", "Bob");
        seed_track(&db, &created.id, "A1", "u-alice");
        seed_track(&db, &created.id, "B1", "u-bob");

        let people = people_data(&db).unwrap();
        assert_eq!(people.rows.len(), 2);
        assert_eq!(people.rows[0].seed_track.as_deref(), Some("A1"));
        assert_eq!(people.rows[1].seed_track.as_deref(), Some("B1"));

        let paused = set_participant_paused(&db, "u-alice", true).unwrap();
        assert_eq!(paused.rows[0].status, "Paused");
        let resumed = set_participant_paused(&db, "u-alice", false).unwrap();
        assert_eq!(resumed.rows[0].status, "Ready");
        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert_eq!(entries[0].action, "Participant resumed");
        assert_eq!(entries[1].action, "Participant paused");

        PlanRepo::insert(
            db.conn(),
            &swap_db::PlanRecord {
                event_id: created.id.clone(),
                version: 1,
                seed: 7,
                rounds: 2,
                settings_json: "{}".to_string(),
                committed_at: 100,
                reason: None,
            },
        )
        .unwrap();
        for (round, track, person) in [(0, "A1", "u-bob"), (0, "B1", "u-alice")] {
            PlanRepo::insert_assignment(
                db.conn(),
                &swap_db::PlanAssignmentRecord {
                    event_id: created.id.clone(),
                    plan_version: 1,
                    round,
                    track_code: track.to_string(),
                    participant_id: person.to_string(),
                },
            )
            .unwrap();
        }

        let plan = plan_data(&db).unwrap();
        assert_eq!(plan.status, "Draft");
        assert_eq!(plan.matrix.len(), 2);
        assert_eq!(plan.graph.edges.len(), 2);
        assert!(
            plan.graph
                .edges
                .iter()
                .any(|edge| edge.track_code == "A1" && edge.participant_name == "Bob")
        );
        assert!(
            plan.matrix
                .iter()
                .find(|track| track.track_code == "A1")
                .unwrap()
                .cells
                .iter()
                .any(|cell| cell.participant_name == "Bob")
        );
        assert!(plan.groups.is_empty());

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_planner_applies_lookup_groups() {
        let (db, directory) = test_db("lookup-groups");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Two Groups".to_string(),
                rounds: Some(9),
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..10 {
            let id = format!("u-{index:02}");
            let name = format!("Person {index:02}");
            let code = format!("T{index:02}");
            seed_person(&db, &created.id, &id, &name);
            seed_track(&db, &created.id, &code, &id);
        }
        lock_host_roster(&db).unwrap();
        let plan = generate_host_plan(&db).unwrap();
        assert_eq!(plan.groups.len(), 2);
        assert!(plan.groups.iter().all(|group| group.size == 5));
        assert!(plan.groups.iter().all(|group| group.tracks == 5));
        assert_eq!(plan.phases.len(), 5);
        assert!(plan.phases.last().unwrap().global_pool);
        assert!(
            plan.warnings
                .iter()
                .any(|warning| warning.id == "group-fallback" && warning.severity == "warn")
        );
        // MSW-107: a generated group plan passes the independent plan check.
        assert!(plan.lock_check.is_none());

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: Group sizes stay in the soft bounds
    #[test]
    fn a_small_group_produces_a_soft_warning() {
        let (db, directory) = test_db("small-group");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Small Group".to_string(),
                rounds: Some(2),
                group_mode: "Manual".to_string(),
                group_count: 1,
                group_size: 3,
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..3 {
            let id = format!("u-{index:02}");
            let name = format!("Person {index:02}");
            let code = format!("T{index:02}");
            seed_person(&db, &created.id, &id, &name);
            seed_track(&db, &created.id, &code, &id);
        }
        lock_host_roster(&db).unwrap();
        let plan = generate_host_plan(&db).unwrap();
        let warning = plan
            .warnings
            .iter()
            .find(|warning| warning.id == "group-size-small")
            .expect("the small group warning is present");
        assert_eq!(warning.severity, "info");
        assert!(warning.detail.contains("3"));

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: Merge is a repair, not a routine phase
    #[test]
    fn group_repair_merges_the_underfilled_group_and_records_it() {
        let (db, directory) = test_db("group-repair");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Repair Groups".to_string(),
                rounds: Some(4),
                group_mode: "Manual".to_string(),
                group_count: 2,
                group_size: 4,
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..10 {
            let id = format!("u-{index:02}");
            let name = format!("Person {index:02}");
            let code = format!("T{index:02}");
            seed_person(&db, &created.id, &id, &name);
            seed_track(&db, &created.id, &code, &id);
        }
        lock_host_roster(&db).unwrap();
        let before = generate_host_plan(&db).unwrap();
        assert_eq!(before.groups.len(), 3);

        let repaired = repair_host_groups(&db).unwrap();
        assert_eq!(repaired.version, 2);
        assert_eq!(repaired.groups.len(), 2);
        assert!(repaired.groups.iter().all(|group| group.size == 5));

        let entries = AuditRepo::list_for_event(db.conn(), &created.id).unwrap();
        let entry = entries
            .iter()
            .find(|entry| entry.action == "Groups repaired")
            .expect("the repair is in the audit log");
        let detail: serde_json::Value = serde_json::from_str(&entry.detail_json).unwrap();
        assert_eq!(detail["from"], serde_json::json!([4, 4, 2]));
        assert_eq!(detail["to"], serde_json::json!([5, 5]));

        assert_eq!(
            repair_host_groups(&db).unwrap_err(),
            "the groups do not need repair"
        );

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn queue_start_and_dispatch_write_offers() {
        let (db, directory) = test_db("queue-dispatch");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Queue Batch".to_string(),
                mode: "Queue".to_string(),
                rounds: Some(3),
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..4 {
            let id = format!("u-{index:02}");
            let name = format!("Person {index:02}");
            let code = format!("T{index:02}");
            seed_person(&db, &created.id, &id, &name);
            seed_track(&db, &created.id, &code, &id);
        }
        lock_host_roster(&db).unwrap();
        start_host_event_with_channel(&db, None, false).unwrap();
        // The start dispatches the first wave (MSW-279).
        let active = AssignmentRepo::list_active(db.conn(), &created.id).unwrap();
        assert_eq!(active.len(), 4, "the start offers one track per person");
        let entries = AuditRepo::list_for_event(db.conn(), &created.id).unwrap();
        assert!(
            entries
                .iter()
                .any(|entry| entry.action == "Async batch sent")
        );
        assert!(entries.iter().any(|entry| entry.action == "Event started"
            && entry.detail_json.contains("\"mode\":\"async\"")));
        // A second wave finds every track held and sends nothing.
        let wave = dispatch_host_queue_wave(&db).unwrap();
        assert_eq!(wave.offers, 0);

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    /// Make the next audit entry with this action fail, to prove that the
    /// change and its audit entry commit together (MSW-147).
    fn fail_audit(db: &Db, action: &str) {
        db.conn()
            .execute_batch(&format!(
                "DROP TRIGGER IF EXISTS inject_audit_failure;
                 CREATE TRIGGER inject_audit_failure BEFORE INSERT ON audit_log
                 WHEN NEW.action = '{action}'
                 BEGIN SELECT RAISE(ABORT, 'injected audit failure'); END;"
            ))
            .unwrap();
    }

    fn heal_audit(db: &Db) {
        db.conn()
            .execute_batch("DROP TRIGGER inject_audit_failure")
            .unwrap();
    }

    // scenario: A failed audit entry leaves no partial change
    #[test]
    fn a_failed_audit_entry_leaves_no_partial_host_write() {
        let (db, directory) = test_db("partial-writes");

        fail_audit(&db, "Event created");
        let draft = EventDraftDto {
            name: "Atomic Create".to_string(),
            ..default_draft()
        };
        assert_eq!(
            create_host_event(&db, draft).unwrap_err(),
            ACTION_NOT_RECORDED
        );
        let events: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(events, 0);
        assert!(
            MetaRepo::get(db.conn(), "host.current_event")
                .unwrap()
                .is_none()
        );
        heal_audit(&db);

        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Atomic Groups".to_string(),
                rounds: Some(4),
                group_mode: "Manual".to_string(),
                group_count: 2,
                group_size: 4,
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..10 {
            let id = format!("u-{index:02}");
            seed_person(&db, &created.id, &id, &format!("Person {index:02}"));
            seed_track(&db, &created.id, &format!("T{index:02}"), &id);
        }
        lock_host_roster(&db).unwrap();

        fail_audit(&db, "Schedule generated");
        assert_eq!(generate_host_plan(&db).unwrap_err(), ACTION_NOT_RECORDED);
        assert!(PlanRepo::latest(db.conn(), &created.id).unwrap().is_none());
        heal_audit(&db);
        generate_host_plan(&db).unwrap();

        fail_audit(&db, "Groups repaired");
        assert_eq!(repair_host_groups(&db).unwrap_err(), ACTION_NOT_RECORDED);
        assert_eq!(
            PlanRepo::latest(db.conn(), &created.id)
                .unwrap()
                .unwrap()
                .version,
            1
        );
        heal_audit(&db);

        fail_audit(&db, "Event started");
        assert_eq!(
            start_host_event_with_channel(&db, None, false).unwrap_err(),
            ACTION_NOT_RECORDED
        );
        assert_eq!(
            EventRepo::get(db.conn(), &created.id)
                .unwrap()
                .unwrap()
                .state,
            EventState::ScheduleReview
        );
        heal_audit(&db);
        start_host_event_with_channel(&db, None, false).unwrap();

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: A failed audit entry leaves no partial change
    #[test]
    fn a_failed_audit_entry_leaves_an_queue_event_unstarted() {
        let (db, directory) = test_db("partial-queue-start");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Atomic Queue".to_string(),
                mode: "Queue".to_string(),
                rounds: Some(3),
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..4 {
            let id = format!("u-{index:02}");
            seed_person(&db, &created.id, &id, &format!("Person {index:02}"));
            seed_track(&db, &created.id, &format!("T{index:02}"), &id);
        }
        lock_host_roster(&db).unwrap();
        fail_audit(&db, "Event started");
        assert_eq!(
            start_host_event_with_channel(&db, None, false).unwrap_err(),
            ACTION_NOT_RECORDED
        );
        assert_eq!(
            EventRepo::get(db.conn(), &created.id)
                .unwrap()
                .unwrap()
                .state,
            EventState::ScheduleReview
        );

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_active_queue_event_offers_the_next_wave_as_its_call() {
        let (db, directory) = test_db("queue-next-call");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Queue Call".to_string(),
                mode: "Queue".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        for index in 0..4 {
            let id = format!("u-{index:02}");
            let code = format!("T{index:02}");
            seed_person(&db, &created.id, &id, &format!("Person {index:02}"));
            seed_track(&db, &created.id, &code, &id);
            // The seed file, so a claim can hand the track on.
            let blob = store
                .store(format!("IMPM-seed-{index}").as_bytes())
                .unwrap();
            swap_db::FileRepo::insert(
                db.conn(),
                &swap_db::FileRecord {
                    id: format!("{}:{code}:1", created.id),
                    event_id: created.id.clone(),
                    track_code: code.clone(),
                    version: 1,
                    holder_id: id.clone(),
                    sha256: blob.sha256.clone(),
                    size: blob.size,
                    extension: "it".to_string(),
                    storage_path: blob.relative_path.clone(),
                    original_sha256: Some(blob.sha256.clone()),
                    original_storage_path: Some(blob.relative_path.clone()),
                    audio_verified: false,
                    scrub_summary_json: "{}".to_string(),
                    created_at: 100,
                    source: "participant".to_string(),
                    basis_version: None,
                    extra_material: false,
                },
            )
            .unwrap();
        }
        lock_host_roster(&db).unwrap();
        start_host_event_with_channel(&db, None, false).unwrap();

        // The start sent the first batch, so every ready person holds an
        // offer. A call to send a batch that would send nothing is a dead end:
        // the queue makes no such call (MSW-279).
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert!(
            mission.next_action.is_none(),
            "{:?}",
            mission.next_action.map(|action| action.title)
        );

        // Three of four people finish their turns. Each of them has two
        // tracks that are not their own and not seen; at most one of those is
        // still held, so a batch now makes an offer whatever the first batch
        // was. The call says so, and says that each batch goes by itself.
        let event_id = created.id.clone();
        let now = now_secs();
        let active = swap_db::AssignmentRepo::list_active(db.conn(), &event_id).unwrap();
        for (index, turn) in active.iter().take(3).enumerate() {
            swap_engine::claim(&db, &store, &event_id, &turn.id, &turn.participant_id, now)
                .unwrap();
            swap_engine::submit(
                &db,
                &store,
                &swap_engine::PassthroughPreparer,
                &swap_engine::SubmitRequest {
                    event_id: &event_id,
                    user_id: &turn.participant_id,
                    filename: "edit.it",
                    bytes: format!("IMPM-edit-{index}").as_bytes(),
                },
                now,
            )
            .unwrap();
        }
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let action = mission.next_action.expect("the queue has a next call");
        assert_eq!(action.action_label, "Send now");
        assert!(
            action.detail.contains("Send now makes "),
            "{}",
            action.detail
        );
        assert!(action.detail.contains("by itself"), "{}", action.detail);
        assert!(!action.title.to_lowercase().contains("round"));
        assert!(!action.detail.to_lowercase().contains("round"));

        let round_word = |value: &str| value.to_lowercase().contains("round");
        for step in &mission.timeline {
            assert!(!round_word(&step.label), "{}", step.label);
            assert!(!round_word(&step.caption), "{}", step.caption);
        }
        for fact in &mission.facts {
            assert!(!round_word(&fact.label), "{}", fact.label);
            assert!(!round_word(&fact.value), "{}", fact.value);
        }

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // D-110: the one host path for a ban, a block in advance, and an unblock.
    // TODO(scenario): The host blocks a person in advance with a pasted link (D-110, proposal pending approval)
    #[test]
    fn the_host_bans_blocks_in_advance_and_unblocks_through_one_path() {
        let (db, directory) = test_db("blocks");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Block Swap".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        seed_person(&db, &created.id, "284019376512385024", "Hana");

        // A ban from the row: the person is out, the row says blocked, and the
        // list names the event.
        let list = block_person(
            &db,
            &BlockRequestDto {
                account: "284019376512385024".to_string(),
                display_name: "Hana".to_string(),
                every_event: false,
                hide_credit: true,
                note: "spam".to_string(),
            },
        )
        .unwrap();
        assert_eq!(list.entries.len(), 1);
        assert_eq!(list.entries[0].event_name.as_deref(), Some("Block Swap"));
        let people = people_data(&db).unwrap();
        let row = people
            .rows
            .iter()
            .find(|row| row.id == "284019376512385024")
            .unwrap();
        assert!(row.blocked);
        assert_eq!(row.status, "Removed");

        // A block in advance from a pasted profile link, for every event.
        let list = block_person(
            &db,
            &BlockRequestDto {
                account: "https://discord.com/users/391000000000000001".to_string(),
                display_name: String::new(),
                every_event: true,
                hide_credit: false,
                note: String::new(),
            },
        )
        .unwrap();
        let ahead = list
            .entries
            .iter()
            .find(|entry| entry.user_id == "391000000000000001")
            .unwrap();
        assert_eq!(ahead.event_id, None);
        assert_eq!(ahead.display_name, "391000000000000001");

        // A typo never blocks a stranger.
        let refused = block_person(
            &db,
            &BlockRequestDto {
                account: "Hana".to_string(),
                display_name: String::new(),
                every_event: true,
                hide_credit: false,
                note: String::new(),
            },
        );
        assert!(refused.unwrap_err().contains("17 to 20 digits"));

        // Unblock each entry in its own scope.
        let list = unblock_person(&db, "391000000000000001", None).unwrap();
        assert_eq!(list.entries.len(), 1);
        let list = unblock_person(&db, "284019376512385024", Some(&created.id)).unwrap();
        assert!(list.entries.is_empty());
        assert!(!people_data(&db).unwrap().rows.iter().any(|row| row.blocked));

        drop(db);
        fs::remove_dir_all(directory).unwrap();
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
            retention_days: old.retention_days + 1,
            ..SettingsDto::default()
        };
        write_settings_at(&path, &new).unwrap();
        assert_eq!(fs::read_to_string(&link).unwrap(), before);
        let saved: SettingsDto = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.retention_days, new.retention_days);
        assert!(!directory.path().join("host-settings.json.partial").exists());
    }

    // scenario: A failed settings save keeps the old settings
    #[test]
    fn a_stop_during_a_settings_save_keeps_the_old_settings_after_a_restart() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("host-settings.json");
        let old = SettingsDto {
            retention_days: 30,
            ..SettingsDto::default()
        };
        write_settings_at(&path, &old).unwrap();
        // The app stopped after it wrote part of the new file.
        fs::write(
            directory.path().join("host-settings.json.partial"),
            b"{\"retentionDays\": 9",
        )
        .unwrap();
        let restarted = read_settings_at(&path).unwrap();
        assert_eq!(restarted.retention_days, 30);
        // The next save replaces the leftover partial file.
        let new = SettingsDto {
            retention_days: 60,
            ..SettingsDto::default()
        };
        write_settings_at(&path, &new).unwrap();
        assert_eq!(read_settings_at(&path).unwrap().retention_days, 60);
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
            retention_days: 7,
            ..SettingsDto::default()
        };
        assert!(write_settings_at(&path, &new).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn a_bad_draft_does_not_create_an_event() {
        let (db, directory) = test_db("bad-draft");
        let draft = EventDraftDto {
            name: "   ".to_string(),
            ..default_draft()
        };
        assert!(create_host_event(&db, draft).is_err());
        assert!(setup_data(&db, "Europe/Stockholm").unwrap().first_run);
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_mission_payload_carries_the_bot_lock_holder() {
        let (db, directory) = test_db("mission-writer");
        let lock = swap_db::writer::WriterLock {
            machine_id: "other-machine".to_string(),
            heartbeat_at: 1_800_000_000,
            epoch: 0,
        };
        let writer =
            crate::backup_host::writer_dto(swap_db::writer::WriterState::Foreign(lock), None, None);
        let mission = mission_control_with_health(
            &db,
            &SettingsDto::default(),
            None,
            Some(writer),
            crate::audio::AudioStatusDto::missing_for_test(),
        )
        .unwrap();
        let json = serde_json::to_value(mission).unwrap();
        // The shell pill reads this before the Backups card has mounted.
        assert_eq!(json["writer"]["state"], "foreign");
        assert_eq!(json["writer"]["heartbeatAt"], 1_800_000_000);
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_first_run_payload_matches_the_ui_contract() {
        let (db, directory) = test_db("first-run");
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let json = serde_json::to_value(mission).unwrap();
        assert_eq!(json["firstRun"], true);
        assert_eq!(json["event"], serde_json::Value::Null);
        assert_eq!(json["bot"]["status"], "Not configured");
        assert!(json["decisions"].as_array().unwrap().is_empty());
        assert!(json["timeline"].as_array().unwrap().is_empty());
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: Mission control leads to the reveal after the last round
    #[test]
    fn the_reveal_next_action_needs_a_mapped_reveal_channel() {
        let reveal = reveal_next_action(true);
        assert_eq!(reveal.action_label, "Reveal event");
        let unmapped = reveal_next_action(false);
        assert_eq!(unmapped.action_label, "Map the reveal channel");
        assert!(
            unmapped
                .detail
                .contains("Map the reveal channel before you reveal")
        );
    }

    #[test]
    fn mission_control_and_audit_log_follow_the_created_event() {
        let (db, directory) = test_db("mission");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Live Mission".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();

        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert!(!mission.first_run);
        let summary = mission.event.as_ref().unwrap();
        assert_eq!(summary.id, created.id);
        assert_eq!(summary.name, "Live Mission");
        assert_eq!(mission.timeline.len(), 5);
        assert_eq!(mission.timeline[0].state, "current");
        // The Round 1 fact went with the seed window (D-118).
        assert_eq!(mission.facts.len(), 6);
        assert!(
            mission
                .facts
                .iter()
                .any(|fact| fact.label == "Audio previews")
        );
        assert_eq!(
            mission.next_action.as_ref().unwrap().action_label,
            "Set up Round 1"
        );

        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].actor, "Host");
        assert_eq!(entries[0].action, "Event created");
        assert_eq!(entries[0].subject, "Live Mission");

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    /// Build a 40-participant event with `rounds` exchange rounds. The host
    /// commands create the state; the harness only measures the loads.
    fn synthetic_event(db: &Db, rounds: u32) -> String {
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

    /// Add 500 host actions so the audit page has older pages.
    fn measured_event(db: &Db, rounds: u32) -> String {
        let event_id = synthetic_event(db, rounds);
        let now = now_secs();
        for index in 0..500 {
            AuditRepo::insert(
                db.conn(),
                &event_id,
                now + 10 + index,
                "Host",
                "Deadline kept",
                None,
                &serde_json::json!({ "note": format!("entry {index}") }).to_string(),
            )
            .unwrap();
        }
        event_id
    }

    fn measured_load<T>(
        db: &mut Db,
        counter: &std::sync::Arc<std::sync::atomic::AtomicUsize>,
        load: impl FnOnce(&Db) -> T,
    ) -> (T, std::time::Duration, usize) {
        counter.store(0, std::sync::atomic::Ordering::Relaxed);
        let started = std::time::Instant::now();
        let value = load(db);
        let elapsed = started.elapsed();
        (
            value,
            elapsed,
            counter.load(std::sync::atomic::Ordering::Relaxed),
        )
    }

    /// MSW-261: measure the mission and audit loads on a synthetic
    /// 40-participant, 10-round event. Read the numbers with
    /// `cargo test -p monsquaz-swap msw261 -- --nocapture`.
    #[test]
    fn msw261_measure_the_mission_and_audit_loads() {
        let (mut db, directory) = test_db("msw261-measure");
        let counter = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        db.trace_queries(counter.clone()).unwrap();
        let event_id = measured_event(&db, 10);
        let settings = SettingsDto::default();

        let (mission, mission_time, mission_queries) = measured_load(&mut db, &counter, |db| {
            mission_control(db, &settings).unwrap()
        });
        let (audit, audit_time, audit_queries) = measured_load(&mut db, &counter, |db| {
            audit_page(db, &settings, AUDIT_PAGE_SIZE, None).unwrap()
        });
        let before = audit.next_before_id;
        let (older, older_time, older_queries) = measured_load(&mut db, &counter, |db| {
            audit_page(db, &settings, AUDIT_PAGE_SIZE, before).unwrap()
        });
        let (last, _, _) = measured_load(&mut db, &counter, |db| {
            audit_page(db, &settings, AUDIT_PAGE_SIZE, older.next_before_id).unwrap()
        });
        eprintln!(
            "MSW-261 mission load: {mission_time:?}, {mission_queries} queries, {} rounds, {} activity rows",
            mission.rounds.len(),
            mission.activity.len()
        );
        eprintln!(
            "MSW-261 audit load: {audit_time:?}, {audit_queries} queries, {} of {} entries",
            audit.entries.len(),
            audit.total
        );
        eprintln!(
            "MSW-261 audit older page: {older_time:?}, {older_queries} queries, {} entries",
            older.entries.len()
        );
        assert_eq!(
            mission.rounds.len() as u32,
            mission.event.as_ref().unwrap().exchange_rounds + 1
        );
        assert_eq!(mission.activity.len(), 6);
        assert_eq!(audit.entries.len(), AUDIT_PAGE_SIZE);
        assert!(audit.has_more);
        assert_eq!(audit.total, 505);
        assert_eq!(older.entries.len(), AUDIT_PAGE_SIZE);
        assert!(older.has_more);
        assert_eq!(last.entries.len(), 105);
        assert!(!last.has_more);
        // The round loop must not reload the plan and the assignments for
        // every round: the query count stays below the 10-round baseline.
        // The fixed overhead grew by a few reads for activity names, the
        // pack name, and the round list. The guard still catches a per-round
        // reload, which would add many more.
        assert!(
            mission_queries < 150,
            "the mission load ran {mission_queries} queries"
        );

        drop(db);
        fs::remove_dir_all(directory).unwrap();
        let _ = event_id;
    }

    /// MSW-261: the batched load returns exactly what one call per round
    /// returned. This is the equivalence guard for the round rows rewrite.
    #[test]
    fn unresolved_turns_for_rounds_matches_one_call_per_round() {
        let (db, directory) = test_db("msw261-turns");
        let event_id = synthetic_event(&db, 10);
        let indexes: Vec<u32> = (0..10).collect();
        let batched = swap_engine::unresolved_turns_for_rounds(&db, &event_id, &indexes).unwrap();
        for index in &indexes {
            assert_eq!(
                batched.get(index).cloned().unwrap_or_default(),
                swap_engine::unresolved_turns(&db, &event_id, *index).unwrap(),
                "round index {index}"
            );
        }
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    /// MSW-261: the round rows read the plan, the assignments, and the passed
    /// slots once, not once per round. The round states still follow the
    /// per-round definition.
    #[test]
    fn the_round_rows_load_scans_the_plan_once() {
        let (mut db, directory) = test_db("msw261-round-rows");
        let counter = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        db.trace_queries(counter.clone()).unwrap();
        let event_id = synthetic_event(&db, 10);
        let event = EventRepo::get(db.conn(), &event_id).unwrap().unwrap();
        let event_summary = summary(&db, &event).unwrap();
        counter.store(0, std::sync::atomic::Ordering::Relaxed);
        let rows = round_rows(&db, &event, &event_summary).unwrap();
        let queries = counter.load(std::sync::atomic::Ordering::Relaxed);
        eprintln!(
            "MSW-261 round_rows: {queries} queries for {} rounds",
            rows.len()
        );
        assert_eq!(rows.len() as u32, event_summary.exchange_rounds + 1);
        // Eleven per-round reloads cost about 55 queries; one pass costs 16.
        assert!(queries < 30, "round_rows ran {queries} queries");
        for (index, row) in rows.iter().skip(1).enumerate() {
            let turns = swap_engine::unresolved_turns(&db, &event_id, index as u32).unwrap();
            let opened = row.cells.iter().any(|cell| cell != "planned");
            let submitted = row
                .cells
                .iter()
                .all(|cell| cell == "submitted" || cell == "gap");
            let expected = if !opened {
                "planned"
            } else if turns.is_empty()
                && submitted
                && (row.round < event_summary.round
                    || matches!(event.state, EventState::Reveal | EventState::Archived))
            {
                "done"
            } else {
                "current"
            };
            assert_eq!(row.state, expected, "round {}", row.round);
        }
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    /// MSW-261: the audit log loads a page, and older pages continue where
    /// the last one stopped. The mission activity never loads the whole log.
    #[test]
    fn the_audit_log_loads_a_page_and_older_pages_continue() {
        let (db, directory) = test_db("msw261-audit-page");
        let event_id = synthetic_event(&db, 2);
        let now = now_secs();
        for index in 0..250 {
            AuditRepo::insert(
                db.conn(),
                &event_id,
                now + 100 + index,
                "Host",
                "Deadline kept",
                None,
                &serde_json::json!({ "note": format!("entry {index}") }).to_string(),
            )
            .unwrap();
        }
        let settings = SettingsDto::default();
        let total = AuditRepo::count(db.conn(), &event_id).unwrap();
        assert!(total > AUDIT_PAGE_SIZE && total <= 2 * AUDIT_PAGE_SIZE);
        let first = audit_page(&db, &settings, AUDIT_PAGE_SIZE, None).unwrap();
        assert_eq!(first.entries.len(), AUDIT_PAGE_SIZE);
        assert!(first.has_more);
        assert_eq!(first.total, total);
        let older = audit_page(&db, &settings, AUDIT_PAGE_SIZE, first.next_before_id).unwrap();
        assert_eq!(older.entries.len(), total - AUDIT_PAGE_SIZE);
        assert!(!older.has_more);

        // The pages are the newest rows, in the same order and content as the
        // full log, with no row repeated or lost.
        let all = audit_log(&db, &settings).unwrap();
        assert_eq!(all.len(), total);
        let mut pages: Vec<String> = first
            .entries
            .iter()
            .chain(older.entries.iter())
            .map(|entry| entry.id.clone())
            .collect();
        let all_ids: Vec<String> = all.iter().map(|entry| entry.id.clone()).collect();
        assert_eq!(pages, all_ids);
        pages.sort();
        pages.dedup();
        assert_eq!(pages.len(), total);

        let mission = mission_control(&db, &settings).unwrap();
        assert_eq!(mission.activity.len(), 6);
        assert_eq!(
            mission.activity[0].action,
            all.first()
                .map(|entry| entry.action.clone())
                .unwrap_or_default()
        );
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_lock_action_counts_signups_without_seeds() {
        let (db, directory) = test_db("lock-counts");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Locked Soon".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..2 {
            let id = format!("u-seed-{index}");
            seed_person(&db, &created.id, &id, &format!("Seed {index}"));
            seed_track(&db, &created.id, &format!("T{index}"), &id);
        }
        for index in 0..2 {
            ParticipantRepo::upsert(
                db.conn(),
                &swap_db::ParticipantRecord {
                    event_id: created.id.clone(),
                    user_id: format!("u-signup-{index}"),
                    display_name: format!("Signup {index}"),
                    role: Role::Participant,
                    membership: Membership::SignedUp,
                    readiness: swap_core::Readiness::Ready,
                    timezone: "UTC".to_string(),
                    max_handoffs: 20,
                    created_at: 100,
                    updated_at: 100,
                },
            )
            .unwrap();
        }
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let event = mission.event.unwrap();
        assert_eq!(event.participants, 4);
        assert_eq!(event.seeded, 2);
        let action = mission.next_action.unwrap();
        assert_eq!(action.action_label, "Close joining");
        // R1 #6: one count with its total, no "invite another seed".
        assert!(
            action.detail.starts_with(
                "2 of 4 people sent their first track. The other 2 can still send one"
            ),
            "{}",
            action.detail
        );
        let seeds = mission
            .decisions
            .iter()
            .find(|decision| decision.kind == "Seeds")
            .unwrap();
        assert_eq!(seeds.title, "2 of 4 people sent their first track");
        assert!(!seeds.detail.contains("invite another seed"));
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_event_length_ignores_unseeded_signups() {
        let (db, directory) = test_db("event-length");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Length".to_string(),
                rounds: None,
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..3 {
            let id = format!("u-seed-{index}");
            seed_person(&db, &created.id, &id, &format!("Seed {index}"));
            seed_track(&db, &created.id, &format!("T{index}"), &id);
        }
        for index in 0..2 {
            ParticipantRepo::upsert(
                db.conn(),
                &swap_db::ParticipantRecord {
                    event_id: created.id.clone(),
                    user_id: format!("u-signup-{index}"),
                    display_name: format!("Signup {index}"),
                    role: Role::Participant,
                    membership: Membership::SignedUp,
                    readiness: swap_core::Readiness::Ready,
                    timezone: "UTC".to_string(),
                    max_handoffs: 20,
                    created_at: 100,
                    updated_at: 100,
                },
            )
            .unwrap();
        }
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let event = mission.event.unwrap();
        assert_eq!(event.seeded, 3);
        assert_eq!(event.exchange_rounds, 2);
        assert_eq!(event.total_rounds, 3);
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_planner_generates_a_real_schedule_from_seeded_tracks() {
        let (db, directory) = test_db("generate-plan");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Three Seeds".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        for (id, name, code) in [
            ("u-alice", "Alice", "A1"),
            ("u-bob", "Bob", "B1"),
            ("u-carol", "Carol", "C1"),
        ] {
            seed_person(&db, &created.id, id, name);
            seed_track(&db, &created.id, code, id);
        }

        lock_host_roster(&db).unwrap();
        let plan = generate_host_plan(&db).unwrap();
        assert_eq!(plan.status, "Draft");
        assert_eq!(plan.matrix.len(), 3);
        assert_eq!(plan.exchange_rounds, 2);
        assert!(plan.matrix.iter().all(|track| track.cells.len() == 2));
        assert!(
            plan.matrix
                .iter()
                .flat_map(|track| track.cells.iter())
                .all(|cell| !cell.participant_id.is_empty())
        );
        for round in 0..plan.exchange_rounds {
            let mut people: Vec<&str> = plan
                .matrix
                .iter()
                .flat_map(|track| track.cells.iter())
                .filter(|cell| cell.round == round)
                .map(|cell| cell.participant_id.as_str())
                .collect();
            people.sort_unstable();
            people.dedup();
            assert_eq!(people.len(), 3, "round {round} must use each person once");
        }
        for track in &plan.matrix {
            for cell in &track.cells {
                let owner = match track.track_code.as_str() {
                    "A1" => "u-alice",
                    "B1" => "u-bob",
                    _ => "u-carol",
                };
                assert_ne!(cell.participant_id, owner);
            }
        }

        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].action, "Schedule generated");
        assert_eq!(entries[0].subject, "Plan v1");
        assert_eq!(
            entries[1].action,
            "Seed round closed and participants fixed"
        );
        assert_eq!(entries[2].action, "Seed round opened");

        let again = generate_host_plan(&db).unwrap();
        assert_eq!(again.status, "Draft");
        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert_eq!(entries[0].subject, "Plan v2");

        let started = start_host_event_with_channel(&db, None, false).unwrap();
        assert!(started.committed);
        assert_eq!(started.status, "Committed");
        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert_eq!(entries[0].action, "Event started");

        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert_eq!(
            mission.next_action.as_ref().unwrap().action_label,
            "Open Round 2"
        );
        assert_eq!(mission.event.as_ref().unwrap().stage, "Active");
        // The seed round is Round 1, complete, so the next round is 2.
        assert_eq!(mission.event.as_ref().unwrap().round, 1);

        let event = current_event(&db).unwrap().unwrap();
        open_round(&db, &event.id, 0, now_secs()).unwrap();
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert!(mission.next_action.is_none());
        assert_eq!(mission.event.as_ref().unwrap().round, 2);

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_deadline_decision_names_the_holder_and_facts_hide_zero_fill_ins() {
        let (db, directory) = test_db("deadline-title");
        create_host_event(
            &db,
            EventDraftDto {
                name: "Named Deadline".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        for (id, name, code) in [
            ("u-alice", "Alice", "A1"),
            ("u-bob", "Bob", "B1"),
            ("u-carol", "Carol", "C1"),
        ] {
            seed_person(&db, &current_event(&db).unwrap().unwrap().id, id, name);
            seed_track(&db, &current_event(&db).unwrap().unwrap().id, code, id);
        }
        lock_host_roster(&db).unwrap();
        generate_host_plan(&db).unwrap();
        start_host_event_with_channel(&db, None, false).unwrap();
        let event = current_event(&db).unwrap().unwrap();
        open_round(&db, &event.id, 0, now_secs()).unwrap();
        let assignment = AssignmentRepo::list_for_event(db.conn(), &event.id)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        swap_db::HostDecisionRepo::insert(
            db.conn(),
            &swap_db::HostDecisionRecord {
                id: "d-deadline".to_string(),
                event_id: event.id.clone(),
                assignment_id: Some(assignment.id.clone()),
                kind: "deadline".to_string(),
                status: "open".to_string(),
                requested_hours: None,
                created_at: now_secs(),
                decided_at: None,
                reason: None,
            },
        )
        .unwrap();
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let name = ParticipantRepo::list_for_event(db.conn(), &event.id)
            .unwrap()
            .into_iter()
            .find(|person| person.user_id == assignment.participant_id)
            .unwrap()
            .display_name;
        let decision = mission
            .decisions
            .iter()
            .find(|decision| decision.kind == "Deadline")
            .unwrap();
        assert_eq!(
            decision.title,
            format!(
                "{name} missed the deadline for {}",
                seed_label(&track_owners(&db, &event.id), &assignment.track_code)
            )
        );
        let people = mission
            .facts
            .iter()
            .find(|fact| fact.label == "People")
            .unwrap();
        assert_eq!(people.value, "3 active");

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // MSW-258: one host card per participant, track, and reason. The card
    // names the person and the fix, never the track code. A retry storm keeps
    // one card, and the card goes when the seed arrives.
    #[test]
    fn a_refused_seed_is_one_host_card_until_the_seed_arrives() {
        let (db, directory) = test_db("seed-refused-card");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Refusals".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        seed_person(&db, &created.id, "u-dana", "Dana");
        seed_person(&db, &created.id, "u-eli", "Eli");
        let record = swap_db::SeedRefusalRecord {
            event_id: created.id.clone(),
            user_id: "u-dana".to_string(),
            track_code: String::new(),
            reason_code: "too_large".to_string(),
            display_name: "Dana".to_string(),
            filename: "R15.it".to_string(),
            reason: "That file is 23.8 MB. This event takes up to 8 MB. Send a smaller file."
                .to_string(),
            fix: "Ask them for a smaller export, or raise the event's file limit.".to_string(),
            created_at: now_secs(),
        };
        assert!(
            swap_db::SeedRefusalRepo::record(db.conn(), &record).unwrap(),
            "the first refusal is a new card"
        );
        // A retry with the same reason is the same refusal.
        assert!(
            !swap_db::SeedRefusalRepo::record(db.conn(), &record).unwrap(),
            "a repeated refusal adds no card"
        );
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let cards: Vec<_> = mission
            .decisions
            .iter()
            .filter(|decision| decision.id.starts_with("seed-refused-"))
            .collect();
        assert_eq!(cards.len(), 1);
        assert!(cards[0].title.contains("Dana"));
        assert!(cards[0].detail.contains("R15.it"));
        assert!(cards[0].detail.contains("23.8 MB"));
        assert!(cards[0].detail.contains("raise the event's file limit"));
        assert!(cards[0].track_code.is_none());
        assert!(!cards[0].detail.contains("Eli"));

        // A different reason is a different card.
        let mut empty = record.clone();
        empty.reason_code = "empty".to_string();
        empty.reason =
            "That file is empty. Export the track again and send the new file.".to_string();
        assert!(swap_db::SeedRefusalRepo::record(db.conn(), &empty).unwrap());
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert_eq!(
            mission
                .decisions
                .iter()
                .filter(|decision| decision.id.starts_with("seed-refused-"))
                .count(),
            2
        );

        // The seed arrived: every card for that person goes.
        swap_db::SeedRefusalRepo::resolve_for_user(db.conn(), &created.id, "u-dana", now_secs())
            .unwrap();
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert!(
            mission
                .decisions
                .iter()
                .all(|decision| !decision.id.starts_with("seed-refused-")),
            "an accepted seed clears the refusal cards"
        );

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_refusal_card_hides_the_track_code_of_a_replacement() {
        let (db, directory) = test_db("seed-refused-track");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Track Refusal".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        seed_person(&db, &created.id, "u-dana", "Dana");
        seed_track(&db, &created.id, "SD4NA", "u-dana");
        swap_db::SeedRefusalRepo::record(
            db.conn(),
            &swap_db::SeedRefusalRecord {
                event_id: created.id.clone(),
                user_id: "u-dana".to_string(),
                track_code: "SD4NA".to_string(),
                reason_code: "too_large".to_string(),
                display_name: "Dana".to_string(),
                filename: "R15.it".to_string(),
                reason: "Send a smaller file.".to_string(),
                fix: "Ask them for a smaller export.".to_string(),
                created_at: now_secs(),
            },
        )
        .unwrap();
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let card = mission
            .decisions
            .iter()
            .find(|decision| decision.id.starts_with("seed-refused-"))
            .unwrap();
        assert!(card.track_code.is_none());
        assert!(!card.detail.contains("SD4NA"));
        assert!(!card.title.contains("SD4NA"));

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_414_day_old_fill_in_card_is_not_the_next_call() {
        let (db, directory) = test_db("stale-fill-in");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Stale Card".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        let now = now_secs();
        swap_db::HostDecisionRepo::insert(
            db.conn(),
            &swap_db::HostDecisionRecord {
                id: "d-stale-fill-in".to_string(),
                event_id: created.id.clone(),
                assignment_id: None,
                kind: "fill_in".to_string(),
                status: "open".to_string(),
                requested_hours: None,
                created_at: now - 414 * 86_400,
                decided_at: None,
                reason: None,
            },
        )
        .unwrap();
        // A restored backup can hold this card after the event revealed.
        EventRepo::set_state(db.conn(), &created.id, EventState::Reveal, now).unwrap();
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert!(
            mission.decisions.iter().all(|card| card.kind != "Fill-in"),
            "a card from an earlier phase must not be the next call"
        );
        assert!(mission.next_action.is_none());

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // D-117 removes the schedule commitment. The start still posts one
    // announcement and writes one audit entry.
    #[test]
    fn starting_an_event_posts_the_announcement() {
        use swap_db::DeliveryRepo;

        let (db, directory) = test_db("start-commitment");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Locked Swap".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        for (id, name, code) in [
            ("u-alice", "Alice", "A1"),
            ("u-bob", "Bob", "B1"),
            ("u-carol", "Carol", "C1"),
        ] {
            seed_person(&db, &created.id, id, name);
            seed_track(&db, &created.id, code, id);
        }
        lock_host_roster(&db).unwrap();
        generate_host_plan(&db).unwrap();
        assert_eq!(DeliveryRepo::count_pending(db.conn()).unwrap(), 0);

        let started = start_host_event_with_channel(&db, Some("announce"), false).unwrap();
        assert!(started.committed);
        let pending = DeliveryRepo::pending(db.conn(), 10).unwrap();
        assert_eq!(
            pending
                .iter()
                .filter(|delivery| delivery.kind == "channel")
                .count(),
            1,
            "one announcement"
        );
        let channel = pending
            .iter()
            .find(|delivery| delivery.kind == "channel")
            .unwrap();
        assert!(
            channel
                .payload
                .windows("announce".len())
                .any(|window| window == b"announce")
        );

        let entries = AuditRepo::list_for_event(db.conn(), &created.id).unwrap();
        let entry = entries
            .iter()
            .find(|entry| entry.action == "Event started")
            .unwrap();
        assert_eq!(entry.subject.as_deref(), Some("Plan v1"));
        let detail: serde_json::Value = serde_json::from_str(&entry.detail_json).unwrap();
        assert!(detail.get("commitment").is_none());
        assert_eq!(detail["announced"], true);

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_event_delete_removes_its_blobs_and_previews_and_keeps_the_other_event_files() {
        let directory = tempfile::tempdir().unwrap();
        let data = directory.path();
        let removed = "a".repeat(64);
        let kept = "b".repeat(64);
        for hash in [&removed, &kept] {
            let folder = data.join("files").join(&hash[..2]);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(hash), b"blob").unwrap();
        }
        fs::create_dir_all(data.join("previews")).unwrap();
        fs::write(data.join("previews").join(format!("{removed}.wav")), b"wav").unwrap();
        fs::write(data.join("previews").join(format!("{kept}.wav")), b"wav").unwrap();

        let (files_removed, warning) = remove_event_files(data, std::slice::from_ref(&removed));

        assert_eq!(files_removed, 1);
        assert!(!warning);
        assert!(
            !data
                .join("files")
                .join(&removed[..2])
                .join(&removed)
                .exists()
        );
        assert!(
            !data
                .join("previews")
                .join(format!("{removed}.wav"))
                .exists()
        );
        assert!(data.join("files").join(&kept[..2]).join(&kept).exists());
        assert!(data.join("previews").join(format!("{kept}.wav")).exists());
    }

    /// Three seeded people, a locked roster, a plan, and an open first round.
    fn running_event(name: &str, policy: &str) -> (Db, PathBuf, String) {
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

    // scenario: The host adds a person with a seed before joining opens
    // A host add with a seed in Draft stores the participant, the track, the
    // file, and one audit entry.
    #[test]
    fn a_draft_add_with_a_seed_stores_the_track() {
        let (db, directory) = test_db("draft-seed-add");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Draft seed".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        let bytes = b"IMPMdraft-seed";
        let outcome = swap_engine::add_seeded_person_as(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            &swap_engine::JoinRequest {
                event_id: &event_id,
                user_id: "u-new",
                display_name: "Mira",
                timezone: "Europe/Stockholm",
                max_handoffs: 2,
                filename: "seed.it",
                bytes,
            },
            500,
        )
        .unwrap();
        let person = ParticipantRepo::get(db.conn(), &event_id, "u-new")
            .unwrap()
            .expect("the person is in the roster");
        assert_eq!(person.role, Role::Participant);
        assert_eq!(person.membership, Membership::Seeded);
        let track = TrackRepo::get(db.conn(), &event_id, &outcome.track_code)
            .unwrap()
            .expect("the seed track exists");
        assert_eq!(track.owner_id, "u-new");
        assert_eq!(
            FileRepo::list_for_track(db.conn(), &event_id, &outcome.track_code)
                .unwrap()
                .len(),
            1
        );
        let actions: Vec<String> = AuditRepo::list_for_event(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect();
        assert!(actions.contains(&"Seed added for participant".to_string()));
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host adds a person before joining opens
    // A host add without a seed before joining opens is signed up, not a
    // fill-in; the seed ask waits for the round.
    #[test]
    fn a_draft_add_without_a_seed_is_signed_up() {
        let (db, directory) = test_db("draft-signed-up-add");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Draft add".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        add_person(&db, "u-new", "Mira", "Europe/Stockholm", 500).unwrap();
        let person = ParticipantRepo::get(db.conn(), &event_id, "u-new")
            .unwrap()
            .expect("the person is in the roster");
        assert_eq!(person.role, Role::Participant);
        assert_eq!(person.membership, Membership::SignedUp);
        fs::remove_dir_all(directory).unwrap();
    }

    fn stored_settings(db: &Db, event_id: &str) -> EventSettings {
        let event = EventRepo::get(db.conn(), event_id).unwrap().unwrap();
        serde_json::from_str(&event.settings_json).unwrap()
    }

    // D-118: the extensions policy and the auto-skip opt-in round-trip.
    #[test]
    fn the_extension_policy_and_auto_skip_round_trip() {
        let (db, directory) = test_db("extension-policy");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Policy".to_string(),
                rounds: Some(2),
                extension_policy: swap_engine::ExtensionPolicy::AutoFirstSixHours,
                auto_skip_grace_hours: Some(12),
                ..default_draft()
            },
        )
        .unwrap();
        let settings = stored_settings(&db, &created.id);
        assert_eq!(
            settings.extension_policy,
            swap_engine::ExtensionPolicy::AutoFirstSixHours
        );
        assert_eq!(settings.auto_skip_grace_hours, Some(12));
        let setup = setup_data(&db, "UTC").unwrap();
        assert_eq!(
            setup.draft.extension_policy,
            swap_engine::ExtensionPolicy::AutoFirstSixHours
        );
        assert_eq!(setup.draft.auto_skip_grace_hours, Some(12));
        let json = serde_json::to_value(&setup.draft).unwrap();
        assert_eq!(json["extensionPolicy"], "auto_first_six_hours");
        assert_eq!(json["autoSkipGraceHours"], 12);
        // A default event keeps every missed turn for the host.
        let (db2, directory2) = test_db("extension-default");
        let plain = create_host_event(
            &db2,
            EventDraftDto {
                name: "Plain".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let settings = stored_settings(&db2, &plain.id);
        assert_eq!(
            settings.extension_policy,
            swap_engine::ExtensionPolicy::AskHost
        );
        assert_eq!(settings.auto_skip_grace_hours, None);
        fs::remove_dir_all(directory).unwrap();
        fs::remove_dir_all(directory2).unwrap();
    }

    // D-117: a new event starts with no pack and no requirement.
    #[test]
    fn a_new_event_has_no_pack_and_saves_the_final_round() {
        let (db, directory) = test_db("fixed-choices");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Fixed".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        // D-117: no upload yet, so the event has no pack.
        assert!(!created.has_pack);
        assert!(created.pack_id.is_none());

        // D-118: the final round length is a real setting. The create path
        // stores it. The engine settings diff does not list it yet, so an
        // edit that changes only this field is an engine follow-up.
        let (db2, directory2) = test_db("final-round");
        let longer = create_host_event(
            &db2,
            EventDraftDto {
                name: "Final".to_string(),
                rounds: Some(2),
                final_round_window_hours: Some(48),
                ..default_draft()
            },
        )
        .unwrap();
        assert_eq!(
            stored_settings(&db2, &longer.id).final_round_window_secs,
            48 * 3600
        );
        fs::remove_dir_all(directory2).unwrap();
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host claims an offer for a participant
    #[test]
    fn the_host_claims_an_offer_for_a_participant() {
        let (db, directory, event_id) = running_event("proxy-claim", "Strict");
        let store = swap_files::BlobStore::new(directory.join("files"));
        let now = now_secs();
        swap_engine::start_event(&db, &event_id, now).unwrap();
        open_round(&db, &event_id, 0, now + 1).unwrap();
        let offer = AssignmentRepo::list_active(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .find(|turn| turn.status == AssignmentStatus::Offered)
            .expect("the round offers a turn");
        // The claim needs the file it sends: store one for the track.
        let blob = store.store(b"IMPM-seed").unwrap();
        swap_db::FileRepo::insert(
            db.conn(),
            &swap_db::FileRecord {
                id: format!("{event_id}:{}:1", offer.track_code),
                event_id: event_id.clone(),
                track_code: offer.track_code.clone(),
                version: 1,
                holder_id: "u-ana".to_string(),
                sha256: blob.sha256.clone(),
                size: blob.size,
                extension: "it".to_string(),
                storage_path: blob.relative_path.clone(),
                original_sha256: Some(blob.sha256.clone()),
                original_storage_path: Some(blob.relative_path.clone()),
                audio_verified: false,
                scrub_summary_json: "{}".to_string(),
                created_at: 100,
                source: "participant".to_string(),
                basis_version: None,
                extra_material: false,
            },
        )
        .unwrap();
        let result = claim_for_participant(&db, &store, &event_id, &offer.participant_id, now + 2);
        if let Err(error) = &result {
            panic!("the host claim failed: {error}");
        }
        let turn = AssignmentRepo::get(db.conn(), &offer.id).unwrap().unwrap();
        assert_eq!(turn.status, AssignmentStatus::Claimed);
        // One receipt names the host and, under D-113, never the track code.
        let receipts: Vec<String> = swap_db::DeliveryRepo::pending(db.conn(), 100)
            .unwrap()
            .into_iter()
            .filter(|record| record.recipient_id.as_deref() == Some(offer.participant_id.as_str()))
            .map(|record| String::from_utf8_lossy(&record.payload).to_string())
            .filter(|payload| payload.contains("The host claimed"))
            .collect();
        assert_eq!(receipts.len(), 1, "{receipts:?}");
        assert!(
            receipts[0].contains("your Round 2 track"),
            "{}",
            receipts[0]
        );
        assert!(!receipts[0].contains(&offer.track_code), "{}", receipts[0]);
        let entries = AuditRepo::list_for_event(db.conn(), &event_id).unwrap();
        assert!(
            entries
                .iter()
                .any(|entry| entry.actor == "Host"
                    && entry.action == "Offer claimed for participant")
        );
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host skips a turn for a participant
    #[test]
    fn the_host_skips_a_turn_for_a_participant() {
        let (db, directory, event_id) = running_event("proxy-skip", "Strict");
        let now = now_secs();
        swap_engine::start_event(&db, &event_id, now).unwrap();
        open_round(&db, &event_id, 0, now + 1).unwrap();
        let assignment = AssignmentRepo::list_active(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .find(|turn| turn.status == AssignmentStatus::Offered)
            .expect("the round offers a turn");
        AssignmentRepo::update_status(db.conn(), &assignment.id, AssignmentStatus::Claimed, now)
            .unwrap();
        swap_engine::skip_for_participant(&db, &event_id, &assignment.participant_id, now + 2)
            .unwrap();
        let turn = AssignmentRepo::get(db.conn(), &assignment.id)
            .unwrap()
            .unwrap();
        assert_eq!(turn.status, AssignmentStatus::SkippedAfterClaim);
        assert!(
            SeenRepo::has(
                db.conn(),
                &event_id,
                &assignment.track_code,
                &assignment.participant_id
            )
            .unwrap()
        );
        let actions: Vec<String> = AuditRepo::list_for_event(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect();
        assert!(actions.contains(&"Turn skipped for participant".to_string()));
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host cannot add a blocked person
    // A blocked person cannot be added, and the reason names the unblock.
    #[test]
    fn a_blocked_person_is_not_added() {
        let (db, directory) = test_db("blocked-add");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Blocked add".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        swap_engine::blocks::block(
            &db,
            &swap_engine::blocks::BlockRequest {
                event_id: Some(&event_id),
                user_id: "u-blocked",
                display_name: "Noor",
                every_event: true,
                hide_credit: false,
                note: "",
            },
            500,
        )
        .unwrap();
        let check = add_person_check(&db, "u-blocked", "Noor", "UTC", 501).unwrap();
        assert!(!check.allowed);
        assert!(check.reason.unwrap().contains("Unblock them"));
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host adds a seed for a signed-up person
    // A host seed upgrades an existing signed-up person instead of creating a
    // duplicate row.
    #[test]
    fn a_host_seed_upgrades_a_signed_up_person() {
        let (db, directory) = test_db("draft-seed-upgrade");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Seed upgrade".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        add_person(&db, "u-new", "Mira", "Europe/Stockholm", 500).unwrap();
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        let outcome = swap_engine::add_seeded_person_as(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            &swap_engine::JoinRequest {
                event_id: &event_id,
                user_id: "u-new",
                display_name: "Mira",
                timezone: "Europe/Stockholm",
                max_handoffs: 2,
                filename: "seed.it",
                bytes: b"IMPMupgraded-seed",
            },
            501,
        )
        .unwrap();
        let person = ParticipantRepo::get(db.conn(), &event_id, "u-new")
            .unwrap()
            .expect("the person stays in the roster");
        assert_eq!(person.membership, Membership::Seeded);
        assert!(
            TrackRepo::get(db.conn(), &event_id, &outcome.track_code)
                .unwrap()
                .is_some()
        );
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host cannot add a person who is in another open event
    #[test]
    fn a_person_in_another_open_event_is_refused() {
        let (db, directory) = test_db("other-open-event");
        let first = create_host_event(
            &db,
            EventDraftDto {
                name: "First".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        add_person(&db, "u-busy", "Mira", "UTC", 500).unwrap();
        let second = create_host_event(
            &db,
            EventDraftDto {
                name: "Second".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        assert_ne!(first.id, second.id);
        let check = add_person_check(&db, "u-busy", "Mira", "UTC", 501).unwrap();
        assert!(!check.allowed);
        assert!(check.reason.unwrap().contains("another open event"));
        fs::remove_dir_all(directory).unwrap();
    }

    // A host seed keeps the person's timezone and readiness.
    #[test]
    fn a_host_seed_keeps_the_signed_up_state() {
        let (db, directory) = test_db("draft-seed-state");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Seed state".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        add_person(&db, "u-new", "Mira", "America/New_York", 500).unwrap();
        let mut person = ParticipantRepo::get(db.conn(), &event_id, "u-new")
            .unwrap()
            .unwrap();
        person.readiness = swap_core::Readiness::Paused;
        ParticipantRepo::upsert(db.conn(), &person).unwrap();
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        swap_engine::add_seeded_person_as(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            &swap_engine::JoinRequest {
                event_id: &event_id,
                user_id: "u-new",
                display_name: "Mira",
                timezone: "UTC",
                max_handoffs: 2,
                filename: "seed.it",
                bytes: b"IMPMstate-seed",
            },
            501,
        )
        .unwrap();
        let person = ParticipantRepo::get(db.conn(), &event_id, "u-new")
            .unwrap()
            .unwrap();
        assert_eq!(person.timezone, "America/New_York");
        assert_eq!(person.readiness, swap_core::Readiness::Paused);
        fs::remove_dir_all(directory).unwrap();
    }

    // A turn that a person still holds always blocks the reveal, even when
    // nobody else could take it: only the host ends a held turn.
    #[test]
    fn a_held_overdue_turn_blocks_the_reveal() {
        let (db, directory, event_id) = running_event("held-blocks", "Strict");
        let now = now_secs();
        swap_engine::start_event(&db, &event_id, now).unwrap();
        open_round(&db, &event_id, 0, now + 1).unwrap();
        let active = AssignmentRepo::list_active(db.conn(), &event_id).unwrap();
        for turn in &active {
            AssignmentRepo::update_status(db.conn(), &turn.id, AssignmentStatus::Overdue, now + 2)
                .unwrap();
        }
        let unresolved = swap_engine::unresolved_turns(&db, &event_id, 0).unwrap();
        assert!(!unresolved.is_empty());
        assert!(unresolved.iter().all(|turn| turn.held));
        let blockers = publish_blockers(
            &db,
            &event_id,
            &std::collections::HashMap::new(),
            &Mode::Classic,
        )
        .unwrap();
        for turn in &active {
            assert!(
                blockers
                    .iter()
                    .any(|blocker| blocker.track_code.as_deref() == Some(turn.track_code.as_str())),
                "a held turn blocks the reveal: {blockers:?}"
            );
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_audit_label_says_queue_for_an_old_async_action() {
        assert_eq!(audit_action_label("Async offer"), "Queue offer");
        assert_eq!(audit_action_label("Async queue stopped"), "Queue stopped");
        assert_eq!(audit_action_label("Round opened"), "Round opened");
    }

    // scenario: The host adds a person after joining closes
    // A strict plan adds a seedless person as a fill-in, never as a planned
    // participant with no track.
    #[test]
    fn a_strict_plan_adds_a_seedless_person_as_a_fill_in() {
        let (db, _directory, _event_id) = running_event("add-person-strict", "Strict");
        let check = add_person_check(&db, "u-new", "Mira", "Europe/Stockholm", now_secs()).unwrap();
        assert!(check.allowed, "{:?}", check.reason);
        assert!(check.fill_in);
        assert_eq!(check.start_round, 2);
        add_person(&db, "u-new", "Mira", "Europe/Stockholm", now_secs()).unwrap();
        let event = current_event(&db).unwrap().unwrap();
        let person = ParticipantRepo::get(db.conn(), &event.id, "u-new")
            .unwrap()
            .expect("the person is in the roster");
        assert_eq!(person.role, Role::FillIn);
    }

    // TODO(scenario): map "A new person joins the next round and the draft is set aside" after approval.
    #[test]
    fn a_flexible_plan_accepts_a_new_person_from_the_next_round() {
        let (db, _directory, _event_id) = running_event("add-person-flexible", "Flexible");
        let check = add_person_check(&db, "u-new", "Mira", "Europe/Stockholm", now_secs()).unwrap();
        assert!(check.allowed, "{:?}", check.reason);
        assert_eq!(check.start_round, 2);
        add_person(&db, "u-new", "Mira", "Europe/Stockholm", now_secs()).unwrap();
        let event = current_event(&db).unwrap().unwrap();
        let person = ParticipantRepo::get(db.conn(), &event.id, "u-new")
            .unwrap()
            .expect("the person is in the roster");
        assert_eq!(person.role, Role::FillIn);
        assert_eq!(person.membership, Membership::Active);
        // A fill-in is not a plan cell, so the draft plan stays.
        assert!(PlanRepo::latest(db.conn(), &event.id).unwrap().is_some());
        let actions: Vec<String> = AuditRepo::list_for_event(db.conn(), &event.id)
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect();
        assert!(actions.contains(&"Participant added".to_string()));
    }

    // TODO(scenario): map "An active event adds a fill-in for the next round" after approval.
    #[test]
    fn an_active_event_adds_a_fill_in_for_the_next_round() {
        let (db, _directory, event_id) = running_event("add-person-active", "Strict");
        let now = now_secs();
        swap_engine::start_event(&db, &event_id, now).unwrap();
        open_round(&db, &event_id, 0, now + 1).unwrap();
        let check = add_person_check(&db, "u-new", "Mira", "Europe/Stockholm", now + 2).unwrap();
        assert!(check.allowed, "{:?}", check.reason);
        assert!(check.fill_in);
        assert_eq!(check.start_round, 2);
        add_person(&db, "u-new", "Mira", "Europe/Stockholm", now + 2).unwrap();
        let person = ParticipantRepo::get(db.conn(), &event_id, "u-new")
            .unwrap()
            .expect("the person is in the roster");
        assert_eq!(person.role, Role::FillIn);
        assert_eq!(person.membership, Membership::Active);
        // The locked plan does not change.
        assert!(PlanRepo::latest(db.conn(), &event_id).unwrap().is_some());
    }

    // TODO(scenario): map "A nudge is one DM for one turn and the audit records it" after approval.
    #[test]
    fn a_nudge_is_recorded_and_rate_limited() {
        let (db, _directory, event_id) = running_event("nudge", "Flexible");
        let now = now_secs();
        swap_engine::start_event(&db, &event_id, now).unwrap();
        let opened = open_round(&db, &event_id, 0, now + 1).unwrap();
        assert!(opened.offers > 0);
        let assignment = AssignmentRepo::list_active(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        // An offer is not a turn yet: the person must claim it first.
        AssignmentRepo::update_status(
            db.conn(),
            &assignment.id,
            AssignmentStatus::Claimed,
            now + 1,
        )
        .unwrap();
        let holder = ParticipantRepo::get(db.conn(), &event_id, &assignment.participant_id)
            .unwrap()
            .unwrap();
        let before = people_data(&db).unwrap();
        let row = before
            .rows
            .iter()
            .find(|row| row.id == holder.user_id)
            .unwrap();
        assert!(row.nudge.allowed, "{:?}", row.nudge.reason);

        let sent = swap_engine::nudge(&db, &event_id, &holder.user_id, now + 2).unwrap();
        assert!(sent.sent);
        let after = people_data(&db).unwrap();
        let row = after
            .rows
            .iter()
            .find(|row| row.id == holder.user_id)
            .unwrap();
        assert!(!row.nudge.allowed);
        assert_eq!(
            row.nudge.reason.as_deref(),
            Some(swap_engine::mid_event::NUDGE_RECENT)
        );
        // A second press inside the window sends nothing.
        let again = swap_engine::nudge(&db, &event_id, &holder.user_id, now + 3).unwrap();
        assert!(!again.sent);
        let pending = swap_db::DeliveryRepo::pending(db.conn(), 10).unwrap();
        assert_eq!(
            pending
                .iter()
                .filter(|row| { String::from_utf8_lossy(&row.payload).contains("A nudge for ") })
                .count(),
            1
        );
        let audits: Vec<_> = AuditRepo::list_for_event(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .filter(|entry| entry.action == "Nudge sent")
            .collect();
        assert_eq!(audits.len(), 1);
    }

    /// MSW-285: the mission DTO, the roster rows, the status post, and the
    /// handover sheet read one count for the same event.
    #[test]
    fn the_missions_numbers_agree_across_surfaces() {
        let directory = tempfile::tempdir().unwrap();
        let store = swap_files::BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory().unwrap();
        let settings = EventSettings {
            mode: Mode::Queue,
            queue_claims_per_participant: Some(2),
            ..EventSettings::default()
        };
        swap_engine::create_event_with_secret(
            &db,
            "evt-numbers",
            "Numbers",
            42,
            &settings,
            Some("0000000000000000000000000000002a"),
            1_000,
        )
        .unwrap();
        MetaRepo::set(db.conn(), "host.current_event", "evt-numbers").unwrap();
        open_seed_round(&db, "evt-numbers", 100_000, None, 1_000).unwrap();
        for index in 0..4u8 {
            let mut bytes = b"IMPM".to_vec();
            bytes.resize(64, index);
            swap_engine::join_with_seed(
                &db,
                &store,
                &swap_engine::PassthroughPreparer,
                &swap_engine::JoinRequest {
                    event_id: "evt-numbers",
                    user_id: &format!("user-{index}"),
                    display_name: &format!("Person {index}"),
                    timezone: "Europe/Stockholm",
                    max_handoffs: 20,
                    filename: "seed.it",
                    bytes: &bytes,
                },
                1_000,
            )
            .unwrap();
        }
        lock_roster(&db, "evt-numbers", 1_100).unwrap();
        start_queue_event(&db, "evt-numbers", 1_200).unwrap();
        dispatch_queue_wave(&db, "evt-numbers", 1_300).unwrap();

        let event = current_event(&db).unwrap().unwrap();
        let summary = summary(&db, &event).unwrap();
        let people = people_data(&db).unwrap();
        let coverage = queue_coverage(&db, "evt-numbers").unwrap();
        let text = swap_engine::status_post::status_post_text(&db, "evt-numbers", 1_300)
            .unwrap()
            .unwrap();
        let sheet = handover_sheet(&db, "evt-numbers", 1_300).unwrap();

        // Mission and People count the same people.
        assert_eq!(summary.participants, coverage.participants);
        assert_eq!(people.rows.len(), coverage.participants);
        // The event states one claim cap, and the claim target multiplies it.
        assert_eq!(summary.claim_cap, 2);
        assert_eq!(
            coverage.target_handoffs,
            summary.claim_cap * coverage.participants
        );
        // Waiting is the claims still reachable, never the whole pair space.
        assert_eq!(
            coverage.waiting_claims,
            coverage.target_handoffs - coverage.exposed_pairs - coverage.offered_pairs
        );
        // The status post Ready count is the roster rule: no track held.
        let ready = people
            .rows
            .iter()
            .filter(|row| {
                row.status == "Ready" && !row.late && row.holding.is_none() && row.expiry_count == 0
            })
            .count();
        if let Some(shown) = text
            .split("Ready ")
            .nth(1)
            .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|value| value.parse::<usize>().ok())
        {
            assert_eq!(shown, ready, "{text}");
        }
        // The round total is one number for the handover sheet and the DTO.
        assert_eq!(sheet.header.rounds, summary.total_rounds);
        assert_eq!(sheet.header.tracks, summary.tracks);
    }
}
