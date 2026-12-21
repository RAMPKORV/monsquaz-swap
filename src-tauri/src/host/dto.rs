//! The data shapes that the host UI reads, and the small builders they share.

use serde::{Deserialize, Serialize};
use swap_core::AssignmentStatus;
use swap_db::{Db, EventRepo, ParticipantRepo, TrackRepo};
use swap_engine::{EventSettings, FillInFlow, Mode, late_seed_feasibility};

use super::zone_or_utc;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionControlDto {
    pub(super) first_run: bool,
    pub(super) event: Option<EventSummaryDto>,
    pub(super) bot: BotHealthDto,
    /// Which computer runs the bot, so the shell pill is right before Settings
    /// opens.
    pub(super) writer: Option<crate::backup_host::WriterDto>,
    pub(super) next_action: Option<NextActionDto>,
    pub(super) decisions: Vec<DecisionDto>,
    pub(super) activity: Vec<ActivityDto>,
    pub(super) timeline: Vec<TimelineStepDto>,
    pub(super) facts: Vec<EventFactDto>,
    pub(super) join: JoinInfoDto,
    pub(super) late_seeds: Vec<LateSeedDto>,
    pub(super) queue_overview: Option<QueueOverviewDto>,
    /// A round is open now, paused or not. Deleting the event waits on it.
    pub(super) open_round: bool,
    pub(super) rounds: Vec<RoundRowDto>,
    pub(super) audio: crate::audio::AudioStatusDto,
    /// Slots the host passed unchanged. The queue hides their gap cards, so a
    /// pass never reopens the same card (MSW-243).
    pub(super) passed_turns: Vec<PassedTurnDto>,
    /// The current round's turns with no resolution yet (MSW-253). A gap card
    /// appears only for these, so a skipped turn never asks again.
    pub(super) unresolved: Vec<UnresolvedTurnDto>,
    /// The starter pack review marks (MSW-124). Host-only: no participant
    /// surface reads them.
    pub(super) seed_reviews: Vec<SeedReviewDto>,
    /// The holes that no assignment row carries (MSW-259). A person who left
    /// leaves a gap with no row, so the card needs the round and the person.
    pub(super) holes: Vec<HoleDto>,
    /// D-113: each track code with its seed owner's display name. The host UI
    /// names a track "Mira's track" and never shows the code. Host-only.
    pub(super) track_owners: std::collections::BTreeMap<String, String>,
    /// D-127: every participant display name. Hide names masks a holder who
    /// has no seed and no submitted credit yet.
    pub(super) people: Vec<String>,
}

/// D-113: a participant message names the turn, never the code: "your Round 3
/// track" in rounds mode, "your track" in queue mode. `round` is the zero-based
/// exchange index of the assignment.
pub(super) fn your_track(db: &Db, event_id: &str, round: u32) -> String {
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
pub(super) fn track_owners(db: &Db, event_id: &str) -> std::collections::BTreeMap<String, String> {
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

/// D-113/D-122: the host label for a track, "Mira's track". "Seed" names only
/// the Round 1 file. The code stays out of host copy; an unknown owner reads
/// "a track".
pub(super) fn track_label(
    owners: &std::collections::BTreeMap<String, String>,
    code: &str,
) -> String {
    owners
        .get(code)
        .map(|owner| swap_engine::copy::possessive_track(owner))
        .unwrap_or_else(|| "a track".to_string())
}

/// The label at the start of a sentence.
pub(super) fn capital(text: &str) -> String {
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
    pub(super) track_code: String,
    pub(super) display_name: String,
    /// One sentence per difference from the pack.
    pub(super) reasons: Vec<String>,
    /// One line that tells the host what to do.
    pub(super) fix: String,
    pub(super) flagged_at: i64,
    /// D-125: why the ask for a new seed is disabled, or None while it is open.
    pub(super) resend_blocked_reason: Option<String>,
}

/// One hole in the open round that has no assignment row (MSW-259).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HoleDto {
    pub(super) round_no: u32,
    pub(super) track_code: String,
    pub(super) participant_id: String,
    pub(super) display_name: String,
    /// Why the plan cell became a hole, in words.
    pub(super) reason: String,
}

/// One turn in the open round that still needs a resolution.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnresolvedTurnDto {
    pub(super) track_code: String,
    pub(super) round_no: u32,
    /// No person can take the track, so the pass is the only resolution.
    pub(super) pass_only: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PassedTurnDto {
    pub(super) round: u32,
    pub(super) track_code: String,
}

/// One round as a pattern row: one cell per track. R1 is the seed round.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundRowDto {
    pub(super) round: u32,
    pub(super) kind: String,
    pub(super) state: String,
    pub(super) deadline_at: Option<i64>,
    /// One status per track: submitted, working, offered, gap, or planned.
    pub(super) cells: Vec<String>,
    /// The track code for each cell, in the same order. Host only.
    pub(super) track_codes: Vec<String>,
    /// D-123: submitted turns in this round whose file arrived late.
    pub(super) late: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueOverviewDto {
    pub(super) tracks: usize,
    pub(super) people: usize,
    pub(super) exposed_pairs: usize,
    pub(super) possible_pairs: usize,
    pub(super) offered_pairs: usize,
    pub(super) claimed_handoffs: usize,
    pub(super) target_handoffs: usize,
    /// Claims a person can still take. Both queue lines read it (MSW-285).
    pub(super) waiting_claims: usize,
    /// Offers the next wave can send now. Zero disables Send now.
    pub(super) ready_now: usize,
    pub(super) paused: usize,
    pub(super) gap_count: usize,
    pub(super) gap_reasons: Vec<GapReasonDto>,
    pub(super) gaps: Vec<QueueGapDto>,
    pub(super) next_wave: u32,
    pub(super) next_release_at: i64,
    /// D-124: the host stopped the queue, or no offer can be made and no turn
    /// is open.
    pub(super) done: bool,
    /// D-126: the host stopped the queue. A stopped queue can still have open
    /// turns, and then it is not done.
    pub(super) stopped: bool,
    /// D-126: the turns that stay open after a stop.
    pub(super) open_turns: usize,
    /// D-126: the deadline of the queue title round, when it has started.
    pub(super) titles_due_at: Option<i64>,
    /// D-126: the title window has ended, so the host may publish and name
    /// any remaining track in the preview.
    pub(super) titles_passed: bool,
    /// D-125: the tracks the stop confirmation names. Zero once the queue is
    /// done or the host stopped it.
    pub(super) tracks_out: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueGapDto {
    pub(super) track_code: String,
    pub(super) participant_id: String,
    pub(super) reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GapReasonDto {
    pub(super) reason: String,
    pub(super) count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct JoinInfoDto {
    pub(super) formats: Vec<String>,
    pub(super) max_file_mib: u64,
}

/// The answer of one event pause or resume (MSW-113).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PauseEventDto {
    /// False when the call changed nothing. `reason` then says why.
    pub(super) changed: bool,
    pub(super) reason: Option<String>,
    /// The pause length on resume, in seconds.
    pub(super) shift_secs: i64,
    pub(super) event: EventSummaryDto,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventSummaryDto {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) mode: String,
    /// The event's stored IANA zone for every displayed deadline.
    pub(super) host_timezone: String,
    pub(super) stage: String,
    pub(super) participants: usize,
    pub(super) seeded: usize,
    pub(super) fill_ins: usize,
    pub(super) tracks: usize,
    pub(super) round: u32,
    /// Exchange rounds R2..RN. Without a plan this is the live length: the
    /// host cap or seeds - 1, never more than seeds - 1.
    pub(super) exchange_rounds: u32,
    /// All rounds: the seed round R1 plus the exchange rounds.
    pub(super) total_rounds: u32,
    /// Compatibility with the pre-reform DTO. It equals `total_rounds`.
    pub(super) rounds: u32,
    /// The exchange cap from the event settings, when the host set one.
    pub(super) exchange_cap: Option<u32>,
    /// The most tracks one person can claim. The queue cap wins when set.
    pub(super) claim_cap: usize,
    pub(super) seed_round_open: bool,
    pub(super) seed_deadline_at: Option<i64>,
    pub(super) late_seed_count: usize,
    pub(super) pack_id: Option<String>,
    /// D-117: pack or no pack. True once the host uploaded a starter pack.
    pub(super) has_pack: bool,
    /// What moves between groups at a phase (D-044).
    pub(super) rotation: &'static str,
    pub(super) open_schedule: bool,
    pub(super) handoff_policy: String,
    pub(super) fill_in_flow: String,
    pub(super) fill_in_window_hours: i64,
    pub(super) fill_in_claim_window_hours: i64,
    /// The round length (queue: the edit window). Round 1 uses it (D-118).
    pub(super) round_window_hours: i64,
    /// The estimate for the first reveal instant, when the event can predict
    /// it. The label says "about" (D-067).
    pub(super) reveal_estimate_at: Option<i64>,
    pub(super) round_deadline_at: Option<i64>,
    /// The explicit event phase: setup, seed-round, seed-complete,
    /// exchange-round, between-rounds, rounds-complete, paused, or revealed.
    pub(super) phase: String,
    /// The next round to open, when the phase waits for one.
    pub(super) next_round: Option<u32>,
    /// When the event paused, for the banner's duration (MSW-113).
    pub(super) paused_at: Option<i64>,
    /// The length of the pause from the server clock (MSW-285).
    pub(super) paused_secs: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RosterLockDto {
    pub(super) active: usize,
    /// Signups with no Round 1 track, dropped at the close (D-117).
    pub(super) dropped: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundOpenDto {
    pub(super) round: u32,
    pub(super) offers: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackDto {
    pub(super) id: String,
    pub(super) filename: String,
    pub(super) sha256: String,
    pub(super) size: u64,
    pub(super) locked: bool,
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

pub(super) fn late_seed_dto(
    db: &Db,
    seed: swap_db::LateSeedRecord,
    now: i64,
) -> Result<LateSeedDto, String> {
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
    pub(super) published: bool,
    pub(super) blocked: Vec<PublishBlockerDto>,
    pub(super) tracks: Vec<RevealTrackDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealTrackDto {
    pub(super) track_code: String,
    pub(super) seed_owner_name: String,
    pub(super) seed_owner: String,
    pub(super) entries: Vec<RevealEntryDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealEntryDto {
    pub(super) round: u32,
    pub(super) display_name: String,
    pub(super) status: String,
    pub(super) fill_in: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishBlockerDto {
    /// What stops the publish, in plain words, naming the exact turn.
    pub(super) message: String,
    /// The turn that mission control opens, when the blocker is one turn.
    pub(super) track_code: Option<String>,
    /// The domain round of that turn: R1 is the seed round.
    pub(super) round_no: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealPackageDto {
    pub(super) event_name: String,
    pub(super) event_state: String,
    pub(super) published: bool,
    /// What stops a publish now, in plain words. Empty when the engine would
    /// accept the reveal: no open assignment and every planned round opened.
    pub(super) publish_blockers: Vec<PublishBlockerDto>,
    pub(super) album: Vec<RevealShowTrackDto>,
    /// D-127: every participant display name, so Hide names masks a blocker
    /// that names a holder with no seed, credit, or comment yet.
    pub(super) people: Vec<String>,
    /// The exact channel messages that the reveal sends, in order.
    pub(super) posts: Vec<String>,
    /// The size of the reveal ZIP, in bytes, when the app can build it (D-106).
    pub(super) album_bytes: Option<u64>,
    /// The upload limit that the transport adapter reports (D-106).
    pub(super) upload_limit: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealShowTrackDto {
    pub(super) position: u32,
    pub(super) track_code: String,
    pub(super) title: Option<String>,
    pub(super) seed_owner_id: String,
    pub(super) seed_owner_name: String,
    pub(super) credits: Vec<RevealShowCreditDto>,
    pub(super) comments: Vec<RevealShowCommentDto>,
    pub(super) versions: Vec<RevealShowVersionDto>,
    pub(super) stats: RevealShowStatsDto,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealShowCreditDto {
    pub(super) round: u32,
    pub(super) participant_id: String,
    pub(super) display_name: String,
    pub(super) status: String,
    pub(super) fill_in: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealShowCommentDto {
    pub(super) id: String,
    pub(super) participant_id: String,
    pub(super) author_name: String,
    pub(super) kind: String,
    pub(super) body: String,
    pub(super) created_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealShowVersionDto {
    pub(super) version: u32,
    pub(super) holder_id: String,
    pub(super) holder_name: String,
    pub(super) role: String,
    pub(super) round: Option<u32>,
    pub(super) file_id: String,
    pub(super) extension: String,
    pub(super) created_at: i64,
    pub(super) playable: bool,
    pub(super) final_version: bool,
    /// True for a version that a rewind kept as credited extra material (D-053).
    pub(super) extra_material: bool,
    /// What this version holds and what its editor changed (D-102). The
    /// reveal page is the host's page, so the summary stays host-only until
    /// the host publishes (D-100).
    pub(super) summary: Option<swap_engine::ChangeSummary>,
    /// D-123: the file arrived after its turn deadline. The seed is never late.
    pub(super) late: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealShowStatsDto {
    pub(super) edits: u32,
    pub(super) fill_ins: u32,
    pub(super) skips: u32,
    pub(super) contributors: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BotHealthDto {
    pub(super) status: String,
    pub(super) label: String,
    pub(super) detail: String,
    pub(super) last_seen: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct NextActionDto {
    pub(super) eyebrow: String,
    pub(super) title: String,
    pub(super) detail: String,
    pub(super) action_label: String,
    pub(super) secondary_label: Option<String>,
    pub(super) tone: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DecisionDto {
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) title: String,
    pub(super) detail: String,
    pub(super) due: String,
    pub(super) action_label: String,
    pub(super) assignment_id: Option<String>,
    pub(super) decision_id: Option<String>,
    pub(super) requested_hours: Option<i64>,
    pub(super) deadline: Option<String>,
    pub(super) new_deadline: Option<String>,
    /// The approved deadline in epoch seconds, so the UI formats it as it
    /// formats every other instant (R1 #16).
    pub(super) new_deadline_at: Option<i64>,
    pub(super) extensions_used: Option<i64>,
    pub(super) due_at: Option<i64>,
    /// The track under decision, when one is known.
    pub(super) track_code: Option<String>,
    /// The domain round number: R1 is the seed round, R2..RN are exchanges.
    pub(super) round_no: Option<u32>,
    /// The host can re-offer the expired pair (MSW-085).
    pub(super) can_reoffer: bool,
    /// The last holder of the track, when one exists.
    pub(super) holder_name: Option<String>,
    /// The live state of that holder's assignment.
    pub(super) holder_state: Option<String>,
    /// The holder's participant ID, so the UI can group a batch by person.
    pub(super) holder_id: Option<String>,
    /// The outage window, on the welcome-back card (D-054).
    pub(super) outage_from: Option<i64>,
    pub(super) outage_to: Option<i64>,
    /// No fill-in candidate exists, so the card offers the pass instead of an
    /// appointment that cannot succeed (MSW-243).
    pub(super) pass_only: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ActivityDto {
    pub(super) id: String,
    pub(super) at: String,
    pub(super) actor: String,
    pub(super) action: String,
    pub(super) subject: String,
    /// The participant names this row shows. Hide names masks each one.
    pub(super) people: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TimelineStepDto {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) caption: String,
    pub(super) state: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct EventFactDto {
    pub(super) label: String,
    pub(super) value: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntryDto {
    pub(super) id: String,
    pub(super) at: String,
    /// The full form for the detail view and the CSV.
    pub(super) at_full: String,
    pub(super) at_seconds: i64,
    pub(super) actor: String,
    pub(super) action: String,
    pub(super) subject: String,
    pub(super) reason: String,
    /// Before and after values for the action, when it changed a value.
    pub(super) changes: Vec<AuditChangeDto>,
    /// The other recorded values, as plain label and text.
    pub(super) details: Vec<AuditFieldDto>,
    pub(super) code: String,
    /// The participant names this entry shows. Hide names masks each one.
    pub(super) people: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuditChangeDto {
    pub(super) label: String,
    pub(super) before: String,
    pub(super) after: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuditFieldDto {
    pub(super) label: String,
    pub(super) value: String,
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
    /// The bot user id. The invite link is built from it after a restart.
    pub(crate) bot_id: String,
    /// The invite link that works from a saved connection.
    pub(crate) bot_invite_url: String,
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
    /// D-133: open the app when the host signs in. True on a new install, so
    /// the bot comes back after a restart.
    pub(crate) start_at_login: bool,
    pub(super) timezone: String,
    pub(super) theme: String,
    pub(super) notifications: NotificationsDto,
}

impl Default for SettingsDto {
    fn default() -> Self {
        Self {
            bot_configured: false,
            bot_identity: String::new(),
            bot_id: String::new(),
            bot_invite_url: String::new(),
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
            start_at_login: true,
            timezone: zone_or_utc(iana_time_zone::get_timezone().ok()),
            theme: "system".to_string(),
            notifications: NotificationsDto {
                deadlines: true,
                bot_offline: true,
                releases: true,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventDraftDto {
    pub(super) name: String,
    pub(super) mode: String,
    pub(super) rounds: Option<u32>,
    pub(super) claim_window_hours: i64,
    pub(super) round_window_hours: i64,
    /// The last round's length (D-118). `None` keeps the stored value.
    #[serde(default)]
    pub(super) final_round_window_hours: Option<i64>,
    pub(super) group_mode: String,
    pub(super) group_count: u32,
    pub(super) group_size: u32,
    pub(super) rotation: String,
    pub(super) schedule_visibility: String,
    pub(super) handoff_policy: String,
    pub(super) queue_claims_per_participant: Option<u32>,
    pub(super) queue_release_time: String,
    /// The host IANA zone for the release wall-clock time (MSW-087).
    #[serde(default)]
    pub(super) host_timezone: String,
    /// `None` disables the claim reminder (MSW-086).
    #[serde(default)]
    pub(super) claim_reminder_hours: Option<i64>,
    /// How the app answers a request for more time (D-118).
    #[serde(default)]
    pub(super) extension_policy: swap_engine::ExtensionPolicy,
    /// D-117: the one host opt-in that moves a track without the host. `None`
    /// keeps every missed turn for the host.
    #[serde(default)]
    pub(super) auto_skip_grace_hours: Option<u32>,
    #[serde(default)]
    pub(super) fill_in_window_hours: Option<i64>,
    #[serde(default)]
    pub(super) fill_in_claim_window_hours: Option<i64>,
    #[serde(default)]
    pub(super) fill_in_flow: Option<FillInFlow>,
    /// Keep one status post in the announcement channel (MSW-196). The
    /// default is on. A missing value keeps the stored value.
    #[serde(default)]
    pub(super) status_post: Option<bool>,
    /// Why the host changes the round length (MSW-114). The host picks one
    /// from a short list, and the audit entry carries it.
    #[serde(default)]
    pub(super) round_length_reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupDataDto {
    pub(super) first_run: bool,
    pub(super) event: Option<EventSummaryDto>,
    pub(super) draft: EventDraftDto,
    pub(super) warnings: Vec<SetupWarningDto>,
    /// True when the roster lock or the reveal froze most settings (MSW-202).
    pub(super) locked: bool,
    /// The plain phrase that says when the settings locked.
    pub(super) locked_when: Option<String>,
    /// The setting keys that the form can still change.
    pub(super) editable: Vec<String>,
    /// A note from the last save, such as a cleared plan (MSW-202).
    pub(super) notice: Option<String>,
    /// The exchange rounds that a plan or an open round already needs. The
    /// rounds field refuses a lower number before the save can.
    pub(super) min_exchange_rounds: u32,
    /// The module extensions the event takes, derived from the starter pack
    /// (D-087). The join preview quotes them.
    pub(super) formats: Vec<String>,
    /// The exact pack DM, built by the engine (D-117: one pack kind).
    pub(super) pack_preview: String,
    /// The shortest round that the phase chain allows (MSW-114).
    pub(super) round_length_min_hours: i64,
    /// The longest allowed round (MSW-114).
    pub(super) round_length_max_hours: i64,
    /// The first round that a length change moves. `None` when no round can
    /// change, and the form shows the control as read-only.
    pub(super) round_length_from_round: Option<u32>,
    /// Why the round length control is read-only, when it is.
    pub(super) round_length_locked_reason: Option<String>,
    /// The event's file limit in MB. Setup and the join preview quote it.
    pub(super) max_file_mib: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SetupWarningDto {
    id: String,
    tone: String,
    title: String,
    detail: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeopleDataDto {
    pub(super) event: Option<EventSummaryDto>,
    pub(super) rows: Vec<PersonRowDto>,
    /// The roster totals, from the engine. The People header reads these,
    /// never a second count of the rows.
    pub(super) counts: RosterCountsDto,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RosterCountsDto {
    pub(super) active: usize,
    pub(super) ready: usize,
    pub(super) paused: usize,
    pub(super) late: usize,
    pub(super) editing: usize,
    pub(super) gone: usize,
    pub(super) fill_ins: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PersonRowDto {
    pub(super) id: String,
    pub(super) display_name: String,
    pub(super) role: String,
    pub(super) status: String,
    pub(super) seed_track: Option<String>,
    pub(super) timezone: String,
    pub(super) max_handoffs: u32,
    /// Handoff turns the person has used or held, from the seen ledger.
    pub(super) handoffs_used: usize,
    /// When the person joined, UTC seconds.
    pub(super) joined_at: i64,
    pub(super) delivery_risk: bool,
    pub(super) away: Vec<AwayDto>,
    /// The bot asked a person who left to come back, and the person has not
    /// answered yet (D-051).
    pub(super) restore_pending: bool,
    /// When a pending restore invite expires, in UTC seconds.
    pub(super) restore_expires_at: Option<i64>,
    /// The person's expired offers. D-117: it only lowers their fill-in
    /// priority; it never blocks an offer.
    pub(super) expiry_count: u32,
    /// The person holds a track past its deadline.
    pub(super) late: bool,
    /// D-123: the person pressed Step in on a track card, so they rank
    /// higher for fill-ins.
    pub(super) step_in: bool,
    /// The track the person holds now, when one exists.
    pub(super) holding: Option<HoldingDto>,
    /// An open offer that the person has not claimed yet.
    pub(super) offer: Option<HoldingDto>,
    /// A turn the person submitted, before the track moves on.
    pub(super) submitted: Option<HoldingDto>,
    /// MSW-246: whether the host can nudge this person now, and why not.
    pub(super) nudge: NudgeDto,
    /// MSW-116: the other account of this person, when a link is open.
    pub(super) linked_name: Option<String>,
    /// D-110: a block covers this person in this event. A blocked person
    /// cannot be restored until the host lifts the block.
    pub(super) blocked: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NudgeDto {
    pub(super) allowed: bool,
    pub(super) reason: Option<String>,
    /// The last nudge for this turn, in UTC seconds.
    pub(super) last_at: Option<i64>,
}

/// MSW-246: the re-check before the host adds a person mid-event.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddPersonCheckDto {
    pub(super) allowed: bool,
    pub(super) name: String,
    /// The round the person starts in, as people see it: R2 is the first
    /// editing round.
    pub(super) start_round: u32,
    /// True when the person takes fill-in turns because the plan is set.
    pub(super) fill_in: bool,
    pub(super) reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HoldingDto {
    pub(super) track_code: String,
    /// The domain round number: R1 is the seed round.
    pub(super) round_no: u32,
    /// The assignment state in plain words.
    pub(super) state: String,
    pub(super) due_at: Option<i64>,
    /// The host added the current version after the deadline (MSW-201).
    pub(super) late_added_by_host: bool,
    /// D-123: the file arrived after the turn deadline, before the round
    /// moved on. It counts; the host sees it marked late.
    pub(super) late: bool,
    /// Extensions already used on this turn. The host menu hides the ask at 2.
    pub(super) extensions_used: i64,
}

/// The assignment state after the host adds a file for a person (MSW-201).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantTurnDto {
    pub(super) participant_id: String,
    pub(super) display_name: String,
    pub(super) track_code: String,
    pub(super) round: u32,
    pub(super) state: String,
    pub(super) due_at: Option<i64>,
    pub(super) submitted_at: Option<i64>,
    pub(super) version: u32,
    pub(super) late_added_by_host: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AwayDto {
    pub(super) id: String,
    pub(super) starts_at: i64,
    pub(super) ends_at: i64,
    pub(super) note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanDataDto {
    pub(super) status: String,
    pub(super) event: Option<EventSummaryDto>,
    pub(super) version: u32,
    pub(super) exchange_rounds: u32,
    pub(super) total_rounds: u32,
    pub(super) gaps: u32,
    pub(super) handoff_policy: String,
    pub(super) open_schedule: bool,
    pub(super) tracks: usize,
    pub(super) participants: usize,
    pub(super) committed: bool,
    pub(super) matrix: Vec<MatrixTrackDto>,
    pub(super) seed_owners: Vec<SeedOwnerDto>,
    pub(super) graph: GraphDto,
    pub(super) groups: Vec<PlannerGroupDto>,
    pub(super) phases: Vec<PlannerPhaseDto>,
    pub(super) warnings: Vec<PlannerWarningDto>,
    /// MSW-107: why the independent plan check refuses the lock, or null.
    pub(super) lock_check: Option<PlanBlockDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlanBlockDto {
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
pub(super) struct SeedOwnerDto {
    pub(super) track_code: String,
    pub(super) owner_id: String,
    pub(super) owner_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MatrixTrackDto {
    pub(super) track_code: String,
    pub(super) owner_id: String,
    pub(super) owner_group: String,
    pub(super) cells: Vec<PlanCellDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEditCandidateDto {
    pub(super) participant_id: String,
    pub(super) participant_name: String,
    pub(super) current_track: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlanCellDto {
    pub(super) round: u32,
    pub(super) track_code: String,
    pub(super) participant_id: String,
    pub(super) participant_name: String,
    /// The live state of the planned holder's assignment, when one exists.
    pub(super) assignment_state: Option<String>,
    /// True when the host can appoint a fill-in for this cell now.
    pub(super) fill_in_available: bool,
}

/// One stable label for an assignment state, shared by the plan matrix and the
/// mission-control decision card.
pub(super) fn assignment_state_label(status: AssignmentStatus) -> &'static str {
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
pub(super) struct GraphDto {
    pub(super) round: u32,
    pub(super) edges: Vec<GraphEdgeDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GraphEdgeDto {
    pub(super) track_code: String,
    pub(super) participant_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlannerGroupDto {
    pub(super) name: String,
    pub(super) size: usize,
    pub(super) tracks: usize,
    pub(super) track_codes: Vec<String>,
    pub(super) participants: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlannerPhaseDto {
    pub(super) index: u32,
    pub(super) start_round: u32,
    pub(super) rounds: u32,
    pub(super) global_pool: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlannerWarningDto {
    pub(super) id: String,
    pub(super) severity: String,
    pub(super) title: String,
    pub(super) detail: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use swap_core::AssignmentStatus;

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
            late: false,
            extensions_used: 0,
        };
        assert_eq!(
            serde_json::to_string(&dto).unwrap(),
            r#"{"trackCode":"S7F3A","roundNo":2,"state":"claimed","dueAt":1764412800,"lateAddedByHost":false,"late":false,"extensionsUsed":0}"#
        );
    }
}
