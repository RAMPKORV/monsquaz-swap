//! The host-only change summary of one delivered version (D-102, MSW-292).
//!
//! At submit the engine measures each version once: `openmpt123 --info` gives
//! the length and the shape, and `module_profile` gives the real sample set for
//! IT, MPTM, XM, and MOD. The facts are stored in `version_facts`. This module
//! reads them back and builds the delta against the version before it. The
//! delta is never stored, so a correction to the rules applies to every old
//! event.
//!
//! The summary is host-only until the reveal. It carries counts, never a
//! sample name, so the sleeve and the ZIP manifest can show it after the reveal
//! without naming a sample that may carry the author or the title.

use std::collections::HashMap;

use serde::Serialize;
use swap_db::{Db, FileRepo, TrackRepo, VersionFactsRecord, VersionFactsRepo};
use swap_files::SampleInfo;

use crate::engine::EngineError;

/// The summary of one version for a host surface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSummary {
    /// The length as `m:ss`, or `None` when the sidecar did not measure it.
    pub length: Option<String>,
    /// The change against the previous version, one line. `None` when there is
    /// no earlier version with facts, or no version at all.
    pub change: Option<String>,
    /// False when this version has no stored facts. The surface says
    /// "not summarised" and shows no number.
    pub summarised: bool,
}

impl ChangeSummary {
    /// The row of a version that the sidecar could not read.
    pub fn missing() -> Self {
        Self {
            length: None,
            change: Some(NOT_SUMMARISED.to_string()),
            summarised: false,
        }
    }

    /// One cell of the handover sheet.
    pub fn change_cell(&self) -> String {
        match (&self.change, self.summarised) {
            (_, false) => NOT_SUMMARISED.to_string(),
            (Some(change), _) => change.clone(),
            (None, true) => String::new(),
        }
    }
}

/// The one sentence that a surface shows when the sidecar gave no facts.
pub const NOT_SUMMARISED: &str = "not summarised";

/// The facts of one version, as the delta reads them. The sample list is
/// `None` when the format or the read gave no names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub duration_ms: Option<u64>,
    pub size: Option<u64>,
    pub patterns: Option<u32>,
    pub orders: Option<u32>,
    pub channels: Option<u32>,
    pub instruments: Option<u32>,
    pub samples: Option<u32>,
    pub sample_list: Option<Vec<SampleInfo>>,
}

impl Facts {
    fn from_record(record: &VersionFactsRecord) -> Self {
        Self {
            duration_ms: record.duration_ms,
            size: record.size,
            patterns: record.patterns,
            orders: record.orders,
            channels: record.channels,
            instruments: record.instruments,
            samples: record.samples,
            sample_list: record
                .sample_names_json
                .as_deref()
                .and_then(|json| serde_json::from_str(json).ok()),
        }
    }
}

/// Read the summary of every stored version of one event, keyed by file id.
/// This is the single read behind the handover sheet, the host review, and the
/// reveal sleeve. It writes nothing.
pub fn summaries_for_event(
    db: &Db,
    event_id: &str,
) -> Result<HashMap<String, ChangeSummary>, EngineError> {
    let records: HashMap<String, Facts> = VersionFactsRepo::list_for_event(db.conn(), event_id)?
        .iter()
        .map(|record| (record.file_id.clone(), Facts::from_record(record)))
        .collect();
    let mut summaries = HashMap::new();
    for track in TrackRepo::list_for_event(db.conn(), event_id)? {
        let mut previous: Option<Facts> = None;
        for file in FileRepo::list_for_track(db.conn(), event_id, &track.code)? {
            let current = records.get(&file.id).cloned();
            let summary = match &current {
                None => ChangeSummary::missing(),
                Some(facts) => ChangeSummary {
                    length: facts.duration_ms.map(format_length),
                    change: previous.as_ref().map(|before| change_line(before, facts)),
                    summarised: true,
                },
            };
            summaries.insert(file.id, summary);
            previous = current;
        }
    }
    Ok(summaries)
}

/// The one line that compares two measured versions. It names counts, never a
/// sample name, because a name can carry the author or the original title.
pub fn change_line(previous: &Facts, current: &Facts) -> String {
    let mut parts = Vec::new();
    if let (Some(before), Some(after)) = (previous.duration_ms, current.duration_ms) {
        if after > before {
            parts.push(format!("{} longer", format_duration(after - before)));
        } else if after < before {
            parts.push(format!("{} shorter", format_duration(before - after)));
        }
    }
    if let (Some(before), Some(after)) = (previous.size, current.size) {
        if after > before {
            parts.push(format!("{} larger", format_size(after - before)));
        } else if after < before {
            parts.push(format!("{} smaller", format_size(before - after)));
        }
    }
    if let (Some(before), Some(after)) = (previous.sample_list.as_ref(), current.sample_list.as_ref())
    {
        let (added, removed, renamed, changed) = sample_diff(before, after);
        parts.extend(count_phrase(added, "sample", "added"));
        parts.extend(count_phrase(removed, "sample", "removed"));
        parts.extend(count_phrase(renamed, "sample", "renamed"));
        parts.extend(count_phrase(changed, "sample", "changed"));
    }
    if let (Some(before), Some(after)) = (previous.patterns, current.patterns) {
        if before != after {
            parts.push(format!("{} (was {before})", count_of(after, "pattern")));
        }
    }
    if let (Some(before), Some(after)) = (previous.orders, current.orders) {
        if before != after {
            parts.push(format!("{} (was {before})", count_of(after, "order")));
        }
    }
    if let (Some(before), Some(after)) = (previous.instruments, current.instruments) {
        if before != after {
            parts.push(format!("{} (was {before})", count_of(after, "instrument")));
        }
    }
    if parts.is_empty() {
        return "no measurable change".to_string();
    }
    parts.join(" · ")
}

/// `m:ss` for a module under an hour, `h:mm:ss` above it.
pub fn format_length(duration_ms: u64) -> String {
    let total_seconds = duration_ms / 1_000;
    let (hours, minutes, seconds) = (
        total_seconds / 3_600,
        (total_seconds % 3_600) / 60,
        total_seconds % 60,
    );
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn format_duration(delta_ms: u64) -> String {
    if delta_ms < 1_000 {
        return format!("{delta_ms} ms");
    }
    let seconds = delta_ms / 1_000;
    if seconds < 60 {
        return format!("{seconds} s");
    }
    format!("{} m {} s", seconds / 60, seconds % 60)
}

fn format_size(bytes: u64) -> String {
    if bytes < 1_024 {
        return format!("{bytes} B");
    }
    format!("{} KB", (bytes + 512) / 1_024)
}

fn count_of(count: u32, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

fn count_phrase(count: u32, noun: &str, verb: &str) -> Option<String> {
    (count > 0).then(|| format!("{} {verb}", count_of(count, noun)))
}

/// Count the samples that one version adds, removes, renames, or changes.
///
/// A sample with the same name and the same bytes did not change. A sample
/// with the same name and other bytes changed. A sample with the same bytes and
/// another name was renamed. The rest are added or removed.
fn sample_diff(previous: &[SampleInfo], current: &[SampleInfo]) -> (u32, u32, u32, u32) {
    let mut old_used = vec![false; previous.len()];
    let mut new_used = vec![false; current.len()];
    for (new_index, sample) in current.iter().enumerate() {
        let found = (0..previous.len()).find(|&index| {
            !old_used[index]
                && previous[index].name == sample.name
                && previous[index].sha256 == sample.sha256
        });
        if let Some(index) = found {
            old_used[index] = true;
            new_used[new_index] = true;
        }
    }
    let mut changed = 0;
    for (new_index, sample) in current.iter().enumerate() {
        if new_used[new_index] {
            continue;
        }
        let found = (0..previous.len())
            .find(|&index| !old_used[index] && previous[index].name == sample.name);
        if let Some(index) = found {
            old_used[index] = true;
            new_used[new_index] = true;
            changed += 1;
        }
    }
    let mut renamed = 0;
    for (new_index, sample) in current.iter().enumerate() {
        if new_used[new_index] {
            continue;
        }
        let found = (0..previous.len()).find(|&index| {
            !old_used[index] && previous[index].sha256 == sample.sha256
        });
        if let Some(index) = found {
            old_used[index] = true;
            new_used[new_index] = true;
            renamed += 1;
        }
    }
    let added = new_used.iter().filter(|used| !**used).count() as u32;
    let removed = old_used.iter().filter(|used| !**used).count() as u32;
    (added, removed, renamed, changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str, hash: &str) -> SampleInfo {
        SampleInfo {
            name: name.to_string(),
            length: 4,
            sha256: hash.to_string(),
        }
    }

    fn facts(samples: Option<Vec<SampleInfo>>) -> Facts {
        Facts {
            duration_ms: Some(60_000),
            size: Some(10_240),
            patterns: Some(1),
            orders: Some(1),
            channels: Some(4),
            instruments: Some(0),
            samples: samples.as_ref().map(|list| list.len() as u32),
            sample_list: samples,
        }
    }

    #[test]
    fn a_length_is_minutes_and_seconds() {
        assert_eq!(format_length(0), "0:00");
        assert_eq!(format_length(184_000), "3:04");
        assert_eq!(format_length(3_723_500), "1:02:03");
    }

    // scenario: an edit shows what it changed against the version before it
    #[test]
    fn an_edit_that_adds_a_sample_and_two_patterns_says_so() {
        let before = facts(Some(vec![sample("kick", "aaa")]));
        let mut after = facts(Some(vec![sample("kick", "aaa"), sample("snare", "bbb")]));
        after.duration_ms = Some(72_000);
        after.size = Some(20_480);
        after.patterns = Some(3);
        after.orders = Some(3);
        assert_eq!(
            change_line(&before, &after),
            "12 s longer · 10 KB larger · 1 sample added · 3 patterns (was 1) · 3 orders (was 1)"
        );
    }

    #[test]
    fn a_renamed_sample_is_one_rename() {
        let before = facts(Some(vec![sample("kick", "aaa")]));
        let after = facts(Some(vec![sample("bass drum", "aaa")]));
        assert_eq!(change_line(&before, &after), "1 sample renamed");
    }

    #[test]
    fn a_sample_with_new_bytes_is_a_change() {
        let before = facts(Some(vec![sample("kick", "aaa")]));
        let after = facts(Some(vec![sample("kick", "bbb")]));
        assert_eq!(change_line(&before, &after), "1 sample changed");
    }

    // scenario: a format without a sample read still reports its counts
    #[test]
    fn an_s3m_edit_reports_counts_and_no_sample_diff() {
        let before = facts(None);
        let mut after = facts(None);
        after.duration_ms = Some(30_000);
        after.patterns = Some(4);
        let line = change_line(&before, &after);
        assert_eq!(line, "30 s shorter · 4 patterns (was 1)");
        assert!(!line.contains("sample"), "{line}");
    }

    #[test]
    fn an_identical_version_has_no_measurable_change() {
        let before = facts(Some(vec![sample("kick", "aaa")]));
        assert_eq!(change_line(&before, &before), "no measurable change");
    }

    // scenario: a sidecar failure shows no summary and no number
    #[test]
    fn a_version_without_facts_is_not_summarised() {
        let summary = ChangeSummary::missing();
        assert!(!summary.summarised);
        assert!(summary.length.is_none());
        assert_eq!(summary.change_cell(), "not summarised");
    }
}
