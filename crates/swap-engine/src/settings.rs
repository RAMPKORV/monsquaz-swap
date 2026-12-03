use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use swap_files::{
    DEFAULT_EXTENSIONS, DEFAULT_MAX_SIZE, FilePolicy, MODULE_EXTENSIONS, is_safe_extension,
};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Classic,
    /// Stored as `async`, the name before D-119, so an older app still reads
    /// the event. `queue` is also read.
    #[serde(rename = "async", alias = "queue")]
    Queue,
}

/// How the bot finds a fill-in for a stranded classic slot (D-040).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FillInFlow {
    /// The host picks one eligible person. A decline or an expiry opens a
    /// host decision.
    #[default]
    HostAppoints,
    /// The bot offers the slot to up to 3 ranked eligible people across both
    /// tiers, one at a time. The first claim wins (D-064).
    AutoChain,
    /// The host orders a list without a size limit. The bot offers the slot
    /// down the list, one person at a time. Tier 1 still comes first; the host
    /// order applies inside each tier (D-050, D-070).
    HostList,
}

/// How the app answers an extension request (D-117, D-118). One event
/// setting; the request buttons (1, 6, 12 hours) and the budget stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionPolicy {
    /// Every request waits for the host. The default.
    #[default]
    AskHost,
    /// The first request of a claimed turn, up to 6 hours, is approved at
    /// once. Every later request waits for the host.
    AutoFirstSixHours,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventSettings {
    pub mode: Mode,
    pub rounds: Option<u32>,
    /// The length of the final round. `None` (the default) follows the round
    /// window. An old event keeps its stored value as an explicit choice.
    pub final_round_window_secs: Option<i64>,
    pub seed_min: u32,
    pub claim_window_secs: i64,
    pub round_window_secs: i64,
    pub max_file_bytes: u64,
    /// The one format of every seed and edit (D-087). A module template
    /// starter pack sets it. `None` keeps `allowed_extensions`: the default
    /// formats, or the saved formats of an event from before D-087.
    pub track_format: Option<String>,
    /// The saved formats of an event from before D-087, or the default set.
    /// Setup no longer changes this list.
    pub allowed_extensions: Vec<String>,
    pub group_mode: Option<String>,
    pub group_count: Option<u32>,
    pub group_size: Option<u32>,
    /// The nested group shape (MSW-071). `None` or an empty list keeps the
    /// flat single level.
    #[serde(default)]
    pub group_levels: Option<Vec<swap_core::GroupLevel>>,
    pub rotation: Option<String>,
    pub scheduler: Option<String>,
    pub schedule_visibility: Option<String>,
    pub handoff_policy: Option<String>,
    // The four queue fields keep their stored `async_` keys from before
    // D-119, so an older app still reads the event.
    #[serde(rename = "async_expected_songs", alias = "queue_expected_songs")]
    pub queue_expected_songs: Option<u32>,
    #[serde(
        rename = "async_claims_per_participant",
        alias = "queue_claims_per_participant"
    )]
    pub queue_claims_per_participant: Option<u32>,
    #[serde(rename = "async_release_time", alias = "queue_release_time")]
    pub queue_release_time: Option<String>,
    #[serde(rename = "async_wave_offset_secs", alias = "queue_wave_offset_secs")]
    pub queue_wave_offset_secs: i64,
    /// The IANA zone of the host for the release wall-clock time (D-042).
    /// `None` keeps the old UTC behaviour for an event that has no zone.
    pub host_timezone: Option<String>,
    /// Seconds after the offer when the bot reminds the holder to claim.
    /// `None` disables the reminder. It must be before the claim window
    /// (MSW-086).
    pub claim_reminder_secs: Option<i64>,
    /// How the app answers an extension request (D-118).
    pub extension_policy: ExtensionPolicy,
    /// The one host-chosen exception to invariant 5 (D-117): when set, a
    /// claimed or overdue turn is skipped this many hours after its deadline.
    /// `None` (the default) keeps every missed turn for the host.
    pub auto_skip_grace_hours: Option<u32>,
    /// The default edit time a fill-in has after the claim, in seconds.
    pub fill_in_window_secs: i64,
    /// The claim window of a chain or host-list fill-in offer, in seconds
    /// (D-069).
    pub fill_in_claim_window_secs: i64,
    pub fill_in_flow: FillInFlow,
    /// Keep one status post in the announcement channel. The post edits in
    /// place and survives a restart (MSW-196). On by default.
    #[serde(default = "status_post_default")]
    pub status_post: bool,
}

fn status_post_default() -> bool {
    true
}

impl Default for EventSettings {
    fn default() -> Self {
        Self {
            mode: Mode::Classic,
            rounds: None,
            final_round_window_secs: None,
            seed_min: 2,
            claim_window_secs: 24 * 60 * 60,
            round_window_secs: 24 * 60 * 60,
            max_file_bytes: DEFAULT_MAX_SIZE,
            track_format: None,
            allowed_extensions: DEFAULT_EXTENSIONS
                .iter()
                .map(|extension| (*extension).to_string())
                .collect(),
            group_mode: None,
            group_count: None,
            group_size: None,
            group_levels: None,
            rotation: None,
            scheduler: None,
            schedule_visibility: None,
            handoff_policy: None,
            queue_expected_songs: None,
            queue_claims_per_participant: None,
            queue_release_time: None,
            queue_wave_offset_secs: 2 * 60 * 60,
            host_timezone: None,
            claim_reminder_secs: Some(12 * 60 * 60),
            extension_policy: ExtensionPolicy::AskHost,
            auto_skip_grace_hours: None,
            fill_in_window_secs: 24 * 60 * 60,
            fill_in_claim_window_secs: 6 * 60 * 60,
            fill_in_flow: FillInFlow::HostAppoints,
            status_post: true,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SettingsError {
    #[error("the claim window must be positive")]
    ClaimWindow,
    #[error("the round window must be positive")]
    RoundWindow,
    #[error("the final round window must be positive")]
    FinalRoundWindow,
    #[error("the seed minimum must be at least 2")]
    SeedMinimum,
    #[error("the maximum file size must be between 1 byte and 20 MB")]
    FileSize,
    #[error("the allowlist must contain at least one extension")]
    EmptyAllowlist,
    #[error("invalid extension: {0}")]
    InvalidExtension(String),
    #[error("the track format must be a supported module format, not {0:?}")]
    TrackFormat(String),
    #[error("the group count must be between 1 and 4")]
    GroupCount,
    #[error("the group size must be between 2 and 20")]
    GroupSize,
    #[error("the nested group level must have between 1 and 10 children")]
    GroupLevel,
    #[error("the scheduler must be balanced, random_matching, or cyclic")]
    Scheduler,
    #[error("the rotation must be participants, track_pools, or merge_resplit")]
    Rotation,
    #[error("the handoff policy must be Strict or Flexible")]
    HandoffPolicy,
    #[error("the expected song count must be between 1 and 1000")]
    QueueSongs,
    #[error("the claims per participant must be between 1 and 40")]
    QueueClaims,
    #[error("the release time must use HH:MM")]
    QueueReleaseTime,
    #[error("the host timezone must be a valid IANA zone")]
    HostTimezone,
    #[error("the claim reminder must be before the end of the claim window")]
    ClaimReminder,
    #[error("the second batch offset must be positive")]
    QueueWaveOffset,
    #[error("the auto-skip grace must be between 1 and 336 hours")]
    AutoSkipGrace,
    #[error("the fill-in window must be between 1 hour and 14 days")]
    FillInWindow,
    #[error("the fill-in claim window must be between 1 and 48 hours")]
    FillInClaimWindow,
}

impl EventSettings {
    /// Older events can hold a reminder that is now invalid, because the
    /// reminder field is newer than the claim window. Disable it on load
    /// instead of failing or sending a reminder after the window (MSW-086).
    /// The reminder is a queue setting, so a classic event keeps no value.
    pub fn normalized(mut self) -> Self {
        let invalid = self
            .claim_reminder_secs
            .is_some_and(|reminder| reminder <= 0 || reminder >= self.claim_window_secs);
        if self.mode != Mode::Queue || invalid {
            self.claim_reminder_secs = None;
        }
        self
    }

    pub fn validate(&self) -> Result<(), SettingsError> {
        if self.claim_window_secs <= 0 {
            return Err(SettingsError::ClaimWindow);
        }
        if self.round_window_secs <= 0 {
            return Err(SettingsError::RoundWindow);
        }
        if self.final_round_window_secs.is_some_and(|secs| secs <= 0) {
            return Err(SettingsError::FinalRoundWindow);
        }
        if self.seed_min < 2 {
            return Err(SettingsError::SeedMinimum);
        }
        if self.max_file_bytes == 0 || self.max_file_bytes > DEFAULT_MAX_SIZE {
            return Err(SettingsError::FileSize);
        }
        if let Some(format) = &self.track_format
            && !MODULE_EXTENSIONS.contains(&format.as_str())
        {
            return Err(SettingsError::TrackFormat(format.clone()));
        }
        if self.track_format.is_none() && self.allowed_extensions.is_empty() {
            return Err(SettingsError::EmptyAllowlist);
        }
        if let Some(count) = self.group_count
            && !(1..=4).contains(&count)
        {
            return Err(SettingsError::GroupCount);
        }
        if let Some(size) = self.group_size
            && !(2..=20).contains(&size)
        {
            return Err(SettingsError::GroupSize);
        }
        if let Some(levels) = &self.group_levels
            && (levels.len() > swap_core::MAX_LEVELS
                || levels
                    .iter()
                    .any(|level| !(1..=swap_core::MAX_CHILD_COUNT).contains(&level.count)))
        {
            return Err(SettingsError::GroupLevel);
        }
        if let Some(scheduler) = &self.scheduler
            && swap_core::ScheduleStrategy::parse(scheduler).is_none()
        {
            return Err(SettingsError::Scheduler);
        }
        if let Some(rotation) = &self.rotation
            && swap_core::GroupRotation::parse(rotation).is_none()
        {
            return Err(SettingsError::Rotation);
        }
        if let Some(policy) = &self.handoff_policy
            && !matches!(policy.as_str(), "Strict" | "Flexible")
        {
            return Err(SettingsError::HandoffPolicy);
        }
        if let Some(songs) = self.queue_expected_songs
            && !(1..=1000).contains(&songs)
        {
            return Err(SettingsError::QueueSongs);
        }
        if let Some(claims) = self.queue_claims_per_participant
            && !(1..=40).contains(&claims)
        {
            return Err(SettingsError::QueueClaims);
        }
        if let Some(time) = &self.queue_release_time {
            let valid = time.len() == 5
                && time.as_bytes()[2] == b':'
                && time
                    .get(..2)
                    .and_then(|hour| hour.parse::<u8>().ok())
                    .is_some_and(|hour| hour < 24)
                && time
                    .get(3..)
                    .and_then(|minute| minute.parse::<u8>().ok())
                    .is_some_and(|minute| minute < 60);
            if !valid {
                return Err(SettingsError::QueueReleaseTime);
            }
        }
        if self.queue_wave_offset_secs <= 0 {
            return Err(SettingsError::QueueWaveOffset);
        }
        if let Some(timezone) = &self.host_timezone
            && timezone.parse::<chrono_tz::Tz>().is_err()
        {
            return Err(SettingsError::HostTimezone);
        }
        if self.mode == Mode::Queue
            && let Some(reminder) = self.claim_reminder_secs
            && (reminder <= 0 || reminder >= self.claim_window_secs)
        {
            return Err(SettingsError::ClaimReminder);
        }
        if let Some(hours) = self.auto_skip_grace_hours
            && !(1..=14 * 24).contains(&hours)
        {
            return Err(SettingsError::AutoSkipGrace);
        }
        if !(60 * 60..=14 * 24 * 60 * 60).contains(&self.fill_in_window_secs) {
            return Err(SettingsError::FillInWindow);
        }
        if !(60 * 60..=48 * 60 * 60).contains(&self.fill_in_claim_window_secs) {
            return Err(SettingsError::FillInClaimWindow);
        }
        let mut seen = BTreeSet::new();
        for extension in &self.allowed_extensions {
            let normalized = normalize_extension(extension);
            if !is_safe_extension(&normalized) {
                return Err(SettingsError::InvalidExtension(extension.clone()));
            }
            if !seen.insert(normalized) {
                return Err(SettingsError::InvalidExtension(extension.clone()));
            }
        }
        Ok(())
    }

    /// The length of the final round: its own value, or the round window.
    pub fn final_round_secs(&self) -> i64 {
        self.final_round_window_secs
            .unwrap_or(self.round_window_secs)
    }

    /// The nested level shape. An empty list means a flat plan.
    pub fn levels(&self) -> Vec<swap_core::GroupLevel> {
        self.group_levels.clone().unwrap_or_default()
    }

    /// The effective rotation. An event with no value rotates participants.
    pub fn rotation(&self) -> swap_core::GroupRotation {
        self.rotation
            .as_deref()
            .and_then(swap_core::GroupRotation::parse)
            .unwrap_or_default()
    }

    pub fn file_policy(&self) -> FilePolicy {
        FilePolicy::from_extensions(self.track_extensions()).with_max_size(self.max_file_bytes)
    }

    /// The formats a seed or an edit can use: the one track format, or the
    /// saved list of an event from before D-087.
    pub fn track_extensions(&self) -> Vec<String> {
        match &self.track_format {
            Some(format) => vec![format.clone()],
            None => self
                .allowed_extensions
                .iter()
                .map(|extension| normalize_extension(extension))
                .collect(),
        }
    }
}

/// "an .it file" or "a .mod file", for participant copy (D-087).
pub fn format_phrase(extension: &str) -> String {
    let vowel_sound = !matches!(extension, "mod" | "669")
        && extension
            .chars()
            .next()
            .is_some_and(|first| "aefhilmnorsx".contains(first));
    let article = if vowel_sound { "an" } else { "a" };
    format!("{article} .{extension} file")
}

fn normalize_extension(extension: &str) -> String {
    extension
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rotation_accepts_three_modes_and_refuses_rotate_both() {
        for value in [
            "Participants",
            "Track pools",
            "Merge/re-split",
            "track_pools",
        ] {
            let settings = EventSettings {
                rotation: Some(value.to_string()),
                ..EventSettings::default()
            };
            settings.validate().unwrap();
        }
        for value in ["Both", "Rotate both"] {
            let settings = EventSettings {
                rotation: Some(value.to_string()),
                ..EventSettings::default()
            };
            assert_eq!(settings.validate(), Err(SettingsError::Rotation), "{value}");
        }
        assert_eq!(
            EventSettings::default().rotation(),
            swap_core::GroupRotation::Participants
        );
    }

    // D-117, D-118: an old event JSON with removed settings still reads,
    // and the removed values fall away.
    #[test]
    fn an_old_event_with_removed_settings_still_reads() {
        let settings: EventSettings = serde_json::from_str(
            r#"{"pack_required": true, "pack_type": "Reference track",
                "expiry_protection": "strike_cooldown",
                "reoffer_after_expiry": "after_cooldown",
                "quiet_hours_start": 22, "quiet_hours_end": 8,
                "skip_visibility": "public_named", "async_late_seeds": true,
                "swap_cadence": "Calendar", "seed_window_secs": 604800}"#,
        )
        .unwrap();
        settings.validate().unwrap();
        assert_eq!(settings.extension_policy, ExtensionPolicy::AskHost);
        assert_eq!(settings.auto_skip_grace_hours, None);
        let saved = serde_json::to_string(&settings).unwrap();
        for gone in [
            "pack_required",
            "pack_type",
            "expiry_protection",
            "reoffer_after_expiry",
            "quiet_hours",
            "skip_visibility",
            "async_late_seeds",
            "swap_cadence",
            "seed_window_secs",
        ] {
            assert!(!saved.contains(gone), "{gone} in {saved}");
        }
    }

    // D-119: the queue mode keeps its stored `async` names, so an older app
    // reads a new event. The `queue` names also read.
    #[test]
    fn the_queue_mode_keeps_its_stored_async_names() {
        let settings = EventSettings {
            mode: Mode::Queue,
            queue_expected_songs: Some(5),
            queue_claims_per_participant: Some(3),
            queue_release_time: Some("18:00".to_string()),
            queue_wave_offset_secs: 60,
            ..EventSettings::default()
        };
        let saved = serde_json::to_value(&settings).unwrap();
        assert_eq!(saved["mode"], "async");
        assert_eq!(saved["async_expected_songs"], 5);
        assert_eq!(saved["async_claims_per_participant"], 3);
        assert_eq!(saved["async_release_time"], "18:00");
        assert_eq!(saved["async_wave_offset_secs"], 60);
        assert!(!saved.to_string().contains("queue"));
        let renamed: EventSettings = serde_json::from_str(
            r#"{"mode": "queue", "queue_expected_songs": 5,
                "queue_claims_per_participant": 3,
                "queue_release_time": "18:00", "queue_wave_offset_secs": 60}"#,
        )
        .unwrap();
        assert_eq!(renamed, settings);
        let old: EventSettings = serde_json::from_value(saved).unwrap();
        assert_eq!(old, settings);
    }

    #[test]
    fn the_auto_skip_grace_is_off_by_default_and_bounded() {
        assert_eq!(EventSettings::default().auto_skip_grace_hours, None);
        for (hours, valid) in [(1, true), (336, true), (0, false), (337, false)] {
            let settings = EventSettings {
                auto_skip_grace_hours: Some(hours),
                ..EventSettings::default()
            };
            assert_eq!(settings.validate().is_ok(), valid, "{hours}");
        }
    }

    #[test]
    fn the_final_round_follows_the_round_window_unless_the_event_stores_one() {
        let settings = EventSettings {
            round_window_secs: 72 * 3_600,
            ..EventSettings::default()
        };
        assert_eq!(settings.final_round_window_secs, None);
        assert_eq!(settings.final_round_secs(), 72 * 3_600);
        let old: EventSettings =
            serde_json::from_str(r#"{"final_round_window_secs": 172800}"#).unwrap();
        assert_eq!(old.final_round_window_secs, Some(172_800));
        assert_eq!(old.final_round_secs(), 172_800);
        let none: EventSettings =
            serde_json::from_str(r#"{"final_round_window_secs": null}"#).unwrap();
        assert_eq!(none.final_round_window_secs, None);
        let zero = EventSettings {
            final_round_window_secs: Some(0),
            ..EventSettings::default()
        };
        assert_eq!(zero.validate(), Err(SettingsError::FinalRoundWindow));
    }

    #[test]
    fn the_default_settings_are_classic_and_valid() {
        let settings = EventSettings::default();
        settings.validate().unwrap();
        assert_eq!(settings.mode, Mode::Classic);
        assert_eq!(settings.claim_window_secs, 86_400);
        assert_eq!(settings.round_window_secs, 86_400);
    }

    #[test]
    fn a_empty_allowlist_is_refused() {
        let settings = EventSettings {
            allowed_extensions: vec![],
            ..EventSettings::default()
        };
        assert_eq!(settings.validate(), Err(SettingsError::EmptyAllowlist));
    }

    #[test]
    fn the_track_format_is_the_only_allowed_format() {
        let settings = EventSettings {
            track_format: Some("it".to_string()),
            allowed_extensions: vec!["xm".to_string(), "wav".to_string()],
            ..EventSettings::default()
        };
        settings.validate().unwrap();
        assert_eq!(settings.track_extensions(), vec!["it"]);
        let policy = settings.file_policy();
        assert!(policy.is_extension_allowed("it"));
        assert!(!policy.is_extension_allowed("xm"));
        assert!(!policy.is_extension_allowed("wav"));
    }

    #[test]
    fn the_track_format_must_be_a_module_format() {
        for format in ["wav", "zip", "../it", ""] {
            let settings = EventSettings {
                track_format: Some(format.to_string()),
                ..EventSettings::default()
            };
            assert_eq!(
                settings.validate(),
                Err(SettingsError::TrackFormat(format.to_string())),
                "{format}"
            );
        }
    }

    #[test]
    fn an_old_event_without_a_track_format_keeps_its_allowlist() {
        let settings: EventSettings =
            serde_json::from_str(r#"{"allowed_extensions": ["it", "wav"]}"#).unwrap();
        assert_eq!(settings.track_format, None);
        assert_eq!(settings.track_extensions(), vec!["it", "wav"]);
    }

    #[test]
    fn a_format_phrase_reads_naturally() {
        assert_eq!(format_phrase("it"), "an .it file");
        assert_eq!(format_phrase("xm"), "an .xm file");
        assert_eq!(format_phrase("mod"), "a .mod file");
        assert_eq!(format_phrase("669"), "a .669 file");
    }

    #[test]
    fn a_path_in_an_extension_is_refused() {
        let settings = EventSettings {
            allowed_extensions: vec!["../it".to_string()],
            ..EventSettings::default()
        };
        assert!(matches!(
            settings.validate(),
            Err(SettingsError::InvalidExtension(_))
        ));
    }

    #[test]
    fn an_unknown_scheduler_is_refused() {
        let settings = EventSettings {
            scheduler: Some("predictable".to_string()),
            ..EventSettings::default()
        };
        assert_eq!(settings.validate(), Err(SettingsError::Scheduler));
    }

    #[test]
    fn the_settings_survive_json() {
        let settings = EventSettings {
            rounds: Some(3),
            allowed_extensions: vec!["IT".to_string(), ".xm".to_string()],
            ..EventSettings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let restored: EventSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, settings);
        assert_eq!(restored.track_extensions(), vec!["it", "xm"]);
    }

    #[test]
    fn the_fill_in_window_defaults_to_24_hours_and_is_bounded() {
        assert_eq!(EventSettings::default().fill_in_window_secs, 86_400);
        for (secs, valid) in [
            (0, false),
            (3_599, false),
            (3_600, true),
            (1_209_600, true),
            (1_209_601, false),
        ] {
            let settings = EventSettings {
                fill_in_window_secs: secs,
                ..EventSettings::default()
            };
            assert_eq!(settings.validate().is_ok(), valid, "{secs}");
        }
    }

    #[test]
    fn the_fill_in_claim_window_defaults_to_6_hours_and_is_bounded() {
        assert_eq!(EventSettings::default().fill_in_claim_window_secs, 21_600);
        for (secs, valid) in [
            (0, false),
            (3_599, false),
            (3_600, true),
            (172_800, true),
            (172_801, false),
        ] {
            let settings = EventSettings {
                fill_in_claim_window_secs: secs,
                ..EventSettings::default()
            };
            assert_eq!(settings.validate().is_ok(), valid, "{secs}");
        }
    }

    #[test]
    fn the_fill_in_flow_uses_snake_case_and_defaults_to_host_appoints() {
        assert_eq!(
            EventSettings::default().fill_in_flow,
            FillInFlow::HostAppoints
        );
        let settings: EventSettings =
            serde_json::from_str(r#"{"fill_in_flow": "auto_chain"}"#).unwrap();
        assert_eq!(settings.fill_in_flow, FillInFlow::AutoChain);
        assert!(serde_json::from_str::<EventSettings>(r#"{"fill_in_flow": "random"}"#).is_err());
    }

    #[test]
    fn an_old_settings_json_uses_defaults() {
        let settings: EventSettings = serde_json::from_str(r#"{"rounds": 2}"#).unwrap();
        assert_eq!(settings.rounds, Some(2));
        assert_eq!(settings.claim_window_secs, 86_400);
        assert_eq!(settings.fill_in_window_secs, 86_400);
        assert_eq!(settings.fill_in_claim_window_secs, 21_600);
        assert_eq!(settings.fill_in_flow, FillInFlow::HostAppoints);
        assert_eq!(settings.claim_reminder_secs, Some(43_200));
        assert_eq!(settings.host_timezone, None);
    }

    // scenario: The claim reminder presets are 6, 12, none, and custom
    #[test]
    fn the_claim_reminder_presets_are_accepted() {
        for (window, reminder) in [
            (24 * 3_600, None),
            (24 * 3_600, Some(6 * 3_600)),
            (24 * 3_600, Some(12 * 3_600)),
            (24 * 3_600, Some(7 * 3_600)),
            (6 * 3_600, Some(5 * 3_600)),
        ] {
            let settings = EventSettings {
                mode: Mode::Queue,
                claim_window_secs: window,
                claim_reminder_secs: reminder,
                ..EventSettings::default()
            };
            settings.validate().unwrap();
        }
    }

    // scenario: The claim reminder must be before the claim window
    #[test]
    fn the_claim_reminder_must_be_before_the_claim_window() {
        for (window, reminder, valid) in [
            (86_400_i64, None, true),
            (86_400, Some(21_600), true),
            (86_400, Some(43_200), true),
            (86_400, Some(86_400), false),
            (86_400, Some(86_401), false),
            (86_400, Some(0), false),
            (86_400, Some(-1), false),
            (6 * 3_600, Some(6 * 3_600), false),
            (6 * 3_600, Some(5 * 3_600), true),
        ] {
            let settings = EventSettings {
                mode: Mode::Queue,
                claim_window_secs: window,
                claim_reminder_secs: reminder,
                ..EventSettings::default()
            };
            assert_eq!(
                settings.validate().is_ok(),
                valid,
                "window={window} reminder={reminder:?}"
            );
        }
    }

    #[test]
    fn a_classic_event_ignores_the_queue_claim_reminder() {
        let settings = EventSettings {
            mode: Mode::Classic,
            claim_window_secs: 6 * 3_600,
            claim_reminder_secs: Some(6 * 3_600),
            ..EventSettings::default()
        };
        settings.validate().unwrap();
        assert_eq!(settings.normalized().claim_reminder_secs, None);

        let settings = EventSettings {
            mode: Mode::Classic,
            claim_window_secs: 24 * 3_600,
            claim_reminder_secs: Some(12 * 3_600),
            ..EventSettings::default()
        };
        assert_eq!(settings.normalized().claim_reminder_secs, None);
    }

    #[test]
    fn an_old_event_disables_a_reminder_that_is_not_before_the_window() {
        let settings = EventSettings {
            mode: Mode::Queue,
            claim_window_secs: 6 * 3_600,
            claim_reminder_secs: Some(12 * 3_600),
            ..EventSettings::default()
        };
        let normalized = settings.normalized();
        assert_eq!(normalized.claim_reminder_secs, None);
        normalized.validate().unwrap();

        let settings = EventSettings {
            mode: Mode::Queue,
            claim_window_secs: 24 * 3_600,
            claim_reminder_secs: Some(12 * 3_600),
            ..EventSettings::default()
        };
        assert_eq!(
            settings.clone().normalized().claim_reminder_secs,
            Some(12 * 3_600)
        );
    }

    #[test]
    fn an_invalid_host_zone_is_refused() {
        let settings = EventSettings {
            host_timezone: Some("Europe/Nowhere".to_string()),
            ..EventSettings::default()
        };
        assert_eq!(settings.validate(), Err(SettingsError::HostTimezone));
        let settings = EventSettings {
            host_timezone: Some("America/New_York".to_string()),
            ..EventSettings::default()
        };
        settings.validate().unwrap();
    }
}
