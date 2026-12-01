//! The host-only change summary of one delivered version (D-102, MSW-292).
//!
//! At intake the preparer measures the delivered bytes once: `openmpt123
//! --info` gives the length and the shape, and `module_profile` gives the
//! samples and the instrument names for IT, MPTM, XM, and MOD. The facts are
//! stored by content hash in `version_facts`. This module reads them back and
//! compares each version with the version that its editor received. The
//! comparison is never stored, so a correction to the rules applies to every
//! old event.
//!
//! The summary is host-only until the reveal (D-100). It also lists the names
//! that are new in a version. A sample name and an instrument name survive the
//! handoff (D-108), so this list is where the host sees a name that gives a
//! person away before the next person does.

use std::collections::HashMap;

use serde::Serialize;
use swap_db::{Db, FileRecord, FileRepo, TrackRepo, VersionFactsRecord, VersionFactsRepo};
use swap_files::SampleFact;

use crate::engine::EngineError;

/// The summary of one version for a host surface.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSummary {
    /// The length as `m:ss`, or `None` when the sidecar did not measure it.
    pub length: Option<String>,
    /// What this version changed against the version that its editor
    /// received, as one line. `None` for a seed, for a rewind, and when one of
    /// the two versions has no facts.
    pub change: Option<String>,
    /// The sample names and the instrument names that are new in this
    /// version. Empty for a seed: the starter pack review covers a seed.
    pub new_names: Vec<String>,
    /// False when this version has no stored facts. The surface says
    /// "not measured" and shows no number.
    pub summarised: bool,
}

impl ChangeSummary {
    /// One cell of the handover sheet: the change, or why there is none.
    pub fn change_cell(&self) -> String {
        if !self.summarised {
            return NOT_SUMMARISED.to_string();
        }
        self.change.clone().unwrap_or_default()
    }
}

/// The words that a surface shows for a version with no facts.
pub const NOT_SUMMARISED: &str = "not measured";

/// The facts of one version, as the comparison reads them. A list is `None`
/// when the format or the read gave none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub duration_ms: Option<u64>,
    pub size: Option<u64>,
    pub patterns: Option<u32>,
    pub orders: Option<u32>,
    pub instruments: Option<u32>,
    pub samples: Option<u32>,
    pub sample_list: Option<Vec<SampleFact>>,
    pub instrument_names: Option<Vec<String>>,
}

impl Facts {
    fn from_record(record: &VersionFactsRecord) -> Self {
        Self {
            duration_ms: record.duration_ms,
            size: record.size,
            patterns: record.patterns,
            orders: record.orders,
            instruments: record.instruments,
            samples: record.samples,
            // A list that does not parse reads as "no list", never as "empty".
            sample_list: record
                .samples_json
                .as_deref()
                .and_then(|json| serde_json::from_str(json).ok()),
            instrument_names: record
                .instruments_json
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
    let facts: HashMap<String, Facts> = VersionFactsRepo::list_for_event(db.conn(), event_id)?
        .iter()
        .map(|record| (record.sha256.clone(), Facts::from_record(record)))
        .collect();
    let mut summaries = HashMap::new();
    for track in TrackRepo::list_for_event(db.conn(), event_id)? {
        let files = FileRepo::list_for_track(db.conn(), event_id, &track.code)?;
        // A quarantined version never reaches the next person, so it is never
        // the version that an editor received.
        let live = FileRepo::list_live_for_track(db.conn(), event_id, &track.code)?;
        for file in &files {
            let received = live
                .iter()
                .rfind(|earlier| earlier.version < file.version)
                .and_then(|earlier| facts.get(&earlier.sha256));
            summaries.insert(
                file.id.clone(),
                summarise(file, facts.get(&file.sha256), received),
            );
        }
    }
    Ok(summaries)
}

fn summarise(
    file: &FileRecord,
    current: Option<&Facts>,
    received: Option<&Facts>,
) -> ChangeSummary {
    let Some(current) = current else {
        return ChangeSummary::default();
    };
    // A rewind copies an earlier version. It is no person's edit, so it has
    // no change line and no new name.
    let compared = if file.source == "rewind" {
        None
    } else {
        received
    };
    ChangeSummary {
        length: current.duration_ms.map(format_length),
        change: compared.map(|before| change_line(before, current)),
        new_names: compared
            .map(|before| new_names(before, current))
            .unwrap_or_default(),
        summarised: true,
    }
}

/// The one line that compares the version a person received with the version
/// that the person delivered. Every part names a fact that both versions
/// measured; a fact that one side lacks is left out.
///
/// The line leads with what a host asks first: how much longer, which samples,
/// how many patterns. A weaker signal speaks only when the stronger one of
/// its kind is silent: the orders when the patterns did not change, the
/// instrument count when no sample fact exists, and the size when nothing
/// else changed. The line then stays short enough to scan in a sheet.
pub fn change_line(before: &Facts, after: &Facts) -> String {
    let mut parts = Vec::new();
    if let (Some(before), Some(after)) = (before.duration_ms, after.duration_ms) {
        // Under one second is the noise of a tempo rounding, not an edit.
        let delta = after.abs_diff(before) / 1_000;
        if delta > 0 {
            let direction = if after > before { "longer" } else { "shorter" };
            parts.push(format!("{} {direction}", format_span(delta)));
        }
    }
    let samples = match (&before.sample_list, &after.sample_list) {
        (Some(old), Some(new)) => {
            let diff = sample_diff(old, new);
            [
                count_phrase(diff.added, "sample", "added"),
                count_phrase(diff.removed, "sample", "removed"),
                count_phrase(diff.changed, "sample", "changed"),
                count_phrase(diff.renamed.len() as u32, "sample", "renamed"),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
        }
        // No sample list on one side: the counts still compare.
        _ => more_or_fewer(before.samples, after.samples, "sample")
            .into_iter()
            .collect(),
    };
    let sample_fact = before.sample_list.is_some() && after.sample_list.is_some()
        || before.samples.is_some() && after.samples.is_some();
    parts.extend(samples);
    let patterns = more_or_fewer(before.patterns, after.patterns, "pattern");
    if patterns.is_none() {
        parts.extend(more_or_fewer(before.orders, after.orders, "order"));
    }
    parts.extend(patterns);
    if !sample_fact {
        parts.extend(more_or_fewer(
            before.instruments,
            after.instruments,
            "instrument",
        ));
    }
    if parts.is_empty()
        && let (Some(before), Some(after)) = (before.size, after.size)
    {
        let delta = (after.abs_diff(before) + 512) / 1_024;
        if delta > 0 {
            let direction = if after > before { "larger" } else { "smaller" };
            parts.push(format!("{delta} KB {direction}"));
        }
    }
    if parts.is_empty() {
        return "no measurable change".to_string();
    }
    parts.join(" · ")
}

/// The names that the delivered version adds: a new sample, the new name of a
/// renamed sample, and an instrument name that the received version did not
/// have. Each name is listed once, in the order of the file.
pub fn new_names(before: &Facts, after: &Facts) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut push = |name: &str| {
        let name = name.trim();
        if !name.is_empty() && !names.iter().any(|known| known == name) {
            names.push(name.to_string());
        }
    };
    if let (Some(old), Some(new)) = (&before.sample_list, &after.sample_list) {
        let diff = sample_diff(old, new);
        for name in diff.added_names.iter().chain(&diff.renamed) {
            push(name);
        }
    }
    if let (Some(old), Some(new)) = (&before.instrument_names, &after.instrument_names) {
        let mut left: Vec<&str> = old.iter().map(String::as_str).collect();
        for name in new {
            match left.iter().position(|known| *known == name) {
                Some(index) => {
                    left.swap_remove(index);
                }
                None => push(name),
            }
        }
    }
    names
}

/// `m:ss` for a module under an hour, `h:mm:ss` above it.
pub fn format_length(duration_ms: u64) -> String {
    let total = duration_ms / 1_000;
    let (hours, minutes, seconds) = (total / 3_600, (total % 3_600) / 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// A span in whole seconds: `12 s`, `2 min`, `2 min 5 s`.
fn format_span(seconds: u64) -> String {
    match (seconds / 60, seconds % 60) {
        (0, seconds) => format!("{seconds} s"),
        (minutes, 0) => format!("{minutes} min"),
        (minutes, seconds) => format!("{minutes} min {seconds} s"),
    }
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

/// `2 more patterns` or `1 fewer pattern`, when both sides measured the count
/// and it changed.
fn more_or_fewer(before: Option<u32>, after: Option<u32>, noun: &str) -> Option<String> {
    let (before, after) = (before?, after?);
    let delta = after.abs_diff(before);
    if delta == 0 {
        return None;
    }
    let plural = if delta == 1 { "" } else { "s" };
    Some(if after > before {
        format!("{delta} more {noun}{plural}")
    } else {
        format!("{delta} fewer {noun}{plural}")
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
struct SampleDiff {
    added: u32,
    removed: u32,
    /// The same name with other audio.
    changed: u32,
    /// The new name of each sample that kept its audio and lost its name.
    renamed: Vec<String>,
    /// The name of each added sample. An added sample can have no name.
    added_names: Vec<String>,
}

/// Compare the samples of two versions.
///
/// The same name with the same audio did not change. The same name with other
/// audio changed. The same audio with another name was renamed. The rest were
/// added or removed. An empty name never pairs two samples by name: two
/// unnamed samples are not "the same sample".
fn sample_diff(before: &[SampleFact], after: &[SampleFact]) -> SampleDiff {
    let mut old_free: Vec<Option<&SampleFact>> = before.iter().map(Some).collect();
    let mut new_free: Vec<Option<&SampleFact>> = after.iter().map(Some).collect();
    // Take the first free old sample that the rule pairs with each new sample.
    let mut pair = |rule: &dyn Fn(&SampleFact, &SampleFact) -> bool| -> Vec<(String, String)> {
        let mut pairs = Vec::new();
        for new_slot in &mut new_free {
            let Some(new) = *new_slot else { continue };
            let found = old_free
                .iter()
                .position(|old| old.is_some_and(|old| rule(old, new)));
            if let Some(index) = found {
                let old = old_free[index].take().expect("the slot was free");
                pairs.push((old.name.clone(), new.name.clone()));
                *new_slot = None;
            }
        }
        pairs
    };
    pair(&|old, new| old.name == new.name && old.sha256 == new.sha256);
    let changed = pair(&|old, new| !new.name.trim().is_empty() && old.name == new.name).len();
    let renamed = pair(&|old, new| old.sha256 == new.sha256)
        .into_iter()
        .map(|(_, new_name)| new_name)
        .collect();
    let added_names: Vec<String> = new_free
        .iter()
        .flatten()
        .map(|new| new.name.clone())
        .collect();
    SampleDiff {
        added: added_names.len() as u32,
        removed: old_free.iter().flatten().count() as u32,
        changed: changed as u32,
        renamed,
        added_names,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str, hash: &str) -> SampleFact {
        SampleFact {
            name: name.to_string(),
            sha256: hash.to_string(),
        }
    }

    fn facts(samples: Option<Vec<SampleFact>>) -> Facts {
        Facts {
            duration_ms: Some(60_000),
            size: Some(10_240),
            patterns: Some(1),
            orders: Some(1),
            instruments: Some(0),
            samples: samples.as_ref().map(|list| list.len() as u32),
            sample_list: samples,
            instrument_names: Some(Vec::new()),
        }
    }

    #[test]
    fn a_length_is_minutes_and_seconds() {
        assert_eq!(format_length(0), "0:00");
        assert_eq!(format_length(184_000), "3:04");
        assert_eq!(format_length(3_723_500), "1:02:03");
    }

    // TODO(scenario): The host sees what one edit changed (D-102, proposal pending approval)
    #[test]
    fn an_edit_that_adds_a_sample_and_two_patterns_says_so() {
        let before = facts(Some(vec![sample("kick", "aaa")]));
        let mut after = facts(Some(vec![sample("kick", "aaa"), sample("snare", "bbb")]));
        after.duration_ms = Some(72_000);
        after.size = Some(20_480);
        after.patterns = Some(3);
        after.orders = Some(3);
        // The orders and the size are weaker signals of the same edit: the
        // patterns and the samples already say it.
        assert_eq!(
            change_line(&before, &after),
            "12 s longer · 1 sample added · 2 more patterns"
        );
        assert_eq!(new_names(&before, &after), ["snare"]);
    }

    #[test]
    fn a_renamed_sample_is_one_rename_and_one_new_name() {
        let before = facts(Some(vec![sample("kick", "aaa")]));
        let after = facts(Some(vec![sample("bass drum", "aaa")]));
        assert_eq!(change_line(&before, &after), "1 sample renamed");
        assert_eq!(new_names(&before, &after), ["bass drum"]);
    }

    #[test]
    fn a_sample_with_new_audio_under_its_name_is_a_change() {
        let before = facts(Some(vec![sample("kick", "aaa")]));
        let after = facts(Some(vec![sample("kick", "bbb")]));
        assert_eq!(change_line(&before, &after), "1 sample changed");
        assert!(new_names(&before, &after).is_empty());
    }

    #[test]
    fn two_unnamed_samples_are_never_paired_by_their_empty_name() {
        let before = facts(Some(vec![sample("", "aaa")]));
        let after = facts(Some(vec![sample("", "bbb")]));
        assert_eq!(
            change_line(&before, &after),
            "1 sample added · 1 sample removed"
        );
        assert!(new_names(&before, &after).is_empty());
    }

    #[test]
    fn a_removed_sample_and_a_shorter_track_read_in_plain_words() {
        let before = facts(Some(vec![sample("kick", "aaa"), sample("hat", "ccc")]));
        let mut after = facts(Some(vec![sample("kick", "aaa")]));
        after.duration_ms = Some(55_000);
        after.patterns = Some(1);
        after.instruments = Some(0);
        let mut longer = before.clone();
        longer.duration_ms = Some(185_000);
        longer.patterns = Some(2);
        longer.instruments = Some(1);
        assert_eq!(
            change_line(&longer, &after),
            "2 min 10 s shorter · 1 sample removed · 1 fewer pattern"
        );
    }

    // TODO(scenario): A format without a sample read still reports its counts (D-102, proposal pending approval)
    #[test]
    fn an_s3m_edit_reports_counts_and_no_sample_diff() {
        let mut before = facts(None);
        before.samples = Some(4);
        let mut after = facts(None);
        after.samples = Some(6);
        after.duration_ms = Some(30_000);
        after.patterns = Some(4);
        let line = change_line(&before, &after);
        assert_eq!(line, "30 s shorter · 2 more samples · 3 more patterns");
        assert!(new_names(&before, &after).is_empty());
    }

    #[test]
    fn a_weaker_signal_speaks_only_when_the_stronger_one_is_silent() {
        // The order list changed and the patterns did not: the orders speak.
        let before = facts(Some(vec![sample("kick", "aaa")]));
        let mut reordered = before.clone();
        reordered.orders = Some(4);
        assert_eq!(change_line(&before, &reordered), "3 more orders");
        // No sample fact on either side: the instrument count speaks.
        let mut plain = facts(None);
        plain.samples = None;
        let mut more = plain.clone();
        more.instruments = Some(2);
        assert_eq!(change_line(&plain, &more), "2 more instruments");
        // Nothing but the size changed: the size speaks.
        let mut larger = before.clone();
        larger.size = Some(10_240 + 4_096);
        assert_eq!(change_line(&before, &larger), "4 KB larger");
    }

    #[test]
    fn a_fact_that_one_side_lacks_is_left_out() {
        let before = Facts {
            size: Some(1_000),
            ..Facts::default()
        };
        let mut after = facts(Some(vec![sample("kick", "aaa")]));
        after.size = Some(1_100);
        // No length, no pattern count, and no sample list before: none of them
        // can be compared, and 100 bytes is under the 1 KB step.
        assert_eq!(change_line(&before, &after), "no measurable change");
    }

    #[test]
    fn a_new_instrument_name_is_listed_once() {
        let mut before = facts(Some(Vec::new()));
        before.instrument_names = Some(vec!["Trumpet".to_string(), "Bass".to_string()]);
        let mut after = facts(Some(Vec::new()));
        after.instrument_names = Some(vec![
            "Trumpet".to_string(),
            "Bass".to_string(),
            "Vox lead".to_string(),
            "Vox lead".to_string(),
            "  ".to_string(),
        ]);
        assert_eq!(new_names(&before, &after), ["Vox lead"]);
    }

    #[test]
    fn an_identical_version_has_no_measurable_change() {
        let before = facts(Some(vec![sample("kick", "aaa")]));
        assert_eq!(change_line(&before, &before), "no measurable change");
    }

    // TODO(scenario): A file that the bot could not measure shows no number (D-102, proposal pending approval)
    #[test]
    fn a_version_without_facts_is_not_summarised() {
        let summary = ChangeSummary::default();
        assert!(!summary.summarised);
        assert!(summary.length.is_none());
        assert_eq!(summary.change_cell(), "not measured");
    }
}
