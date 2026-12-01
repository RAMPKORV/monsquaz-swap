//! The measured facts of one delivered module (D-102, MSW-292).
//!
//! One `openmpt123 --info` call gives the length and the shape of a module
//! without a render. `module_profile` adds the samples and the instrument
//! names for the formats that this crate reads. The facts are host-only: they
//! feed the handover sheet, the host review, and the album sleeve after the
//! reveal, never a participant message.
//!
//! The facts are measured on the delivered bytes, after the scrub. A sample
//! name and an instrument name survive the scrub (D-108), so the facts hold
//! the names that the next person reads, and a name that held the sender's
//! own name is already blank here. The host reads the new names in the change
//! summary: that is the one place where a leak through a name shows before
//! the reveal.
//!
//! The parser is deliberately tolerant. `--info` has no machine format, so a
//! key that moves or disappears leaves a `None` field. A missing fact is never
//! replaced with a guessed number.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use wait_timeout::ChildExt;

use crate::pack::module_profile;
use crate::policy::{FileKind, is_safe_extension};

/// The longest that one `--info` call may take. The call only reads headers.
const INFO_TIMEOUT: Duration = Duration::from_secs(15);

/// The most `--info` output that the parser reads.
const INFO_LIMIT: u64 = 64 * 1024;

/// What one module holds, as the app measured it. Every field is optional: a
/// format or a sidecar can leave one unreadable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleFacts {
    pub duration_ms: Option<u64>,
    /// The delivered file size in bytes.
    pub size: Option<u64>,
    pub patterns: Option<u32>,
    pub orders: Option<u32>,
    pub channels: Option<u32>,
    pub instruments: Option<u32>,
    pub samples: Option<u32>,
    /// The samples that hold audio, in slot order. `None` for a format that
    /// this crate cannot read, and for a failed read. A `None` list means
    /// "no sample diff", never "no samples".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_list: Option<Vec<SampleFact>>,
    /// The instrument names, in slot order, with the same `None` rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrument_names: Option<Vec<String>>,
}

/// One sample of a delivered module: the name that the next person reads and
/// the hash of its audio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampleFact {
    pub name: String,
    pub sha256: String,
}

/// Read the facts of one module. `binary` is the pinned sidecar; `None` means
/// the app runs without it. The size is always known. The length and the shape
/// need the sidecar, and the sample audio needs a format that this crate
/// reads. A fact that cannot be measured stays `None`.
pub fn module_facts(binary: Option<&Path>, bytes: &[u8], kind: FileKind) -> Option<ModuleFacts> {
    if !kind.is_module() || !is_safe_extension(extension_of(kind)) {
        return None;
    }
    let parsed = binary
        .and_then(|binary| info_text(binary, bytes, kind))
        .map(|info| parse_info(&info))
        .unwrap_or_default();
    let profile = module_profile(bytes, kind);
    let sample_list = profile.as_ref().map(|profile| {
        profile
            .samples
            .iter()
            .map(|sample| SampleFact {
                name: sample.name.clone(),
                sha256: sample.sha256.clone(),
            })
            .collect::<Vec<_>>()
    });
    Some(ModuleFacts {
        duration_ms: parsed.duration_ms,
        size: Some(bytes.len() as u64),
        patterns: parsed.patterns,
        orders: parsed.orders,
        channels: parsed.channels,
        instruments: parsed.instruments,
        // The profile counts the samples that hold audio. `--info` counts the
        // slots, so it is only the fallback.
        samples: sample_list
            .as_ref()
            .map(|samples| samples.len() as u32)
            .or(parsed.samples),
        sample_list,
        instrument_names: profile.map(|profile| profile.instruments),
    })
}

/// The keys that `openmpt123 --info` prints. A value that does not parse stays
/// `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InfoFacts {
    pub duration_ms: Option<u64>,
    pub patterns: Option<u32>,
    pub orders: Option<u32>,
    pub channels: Option<u32>,
    pub instruments: Option<u32>,
    pub samples: Option<u32>,
}

/// Parse the `Key....: value` lines of `openmpt123 --info`. The key is matched
/// without its dots and in lower case, so a version that changes the dot count
/// still parses. An unknown key is ignored.
pub fn parse_info(text: &str) -> InfoFacts {
    let mut facts = InfoFacts::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().trim_end_matches('.').to_ascii_lowercase();
        let value = value.trim();
        let count = || value.parse::<u32>().ok();
        match key.as_str() {
            "duration" => facts.duration_ms = facts.duration_ms.or_else(|| parse_duration(value)),
            "patterns" => facts.patterns = facts.patterns.or_else(count),
            "orders" => facts.orders = facts.orders.or_else(count),
            "channels" => facts.channels = facts.channels.or_else(count),
            "instruments" => facts.instruments = facts.instruments.or_else(count),
            "samples" => facts.samples = facts.samples.or_else(count),
            _ => {}
        }
    }
    facts
}

/// `hh:mm:ss.mmm`, `mm:ss.mmm`, or `ss.mmm` to milliseconds.
fn parse_duration(value: &str) -> Option<u64> {
    let mut parts: Vec<&str> = value.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let seconds = parts.pop()?;
    let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
    if !whole.chars().all(|character| character.is_ascii_digit()) || whole.is_empty() {
        return None;
    }
    let mut total = whole.parse::<u64>().ok()?.checked_mul(1_000)?;
    if !fraction.is_empty() {
        if !fraction.chars().all(|character| character.is_ascii_digit()) {
            return None;
        }
        let digits: String = fraction.chars().take(3).collect();
        let padded = format!("{digits:0<3}");
        total = total.checked_add(padded.parse::<u64>().ok()?)?;
    }
    let scale = match parts.len() {
        0 => 0,
        1 => 60_000,
        2 => 3_600_000,
        _ => return None,
    };
    let mut rest = 0u64;
    if parts.len() == 2 {
        rest = parts[0].parse::<u64>().ok()?.checked_mul(3_600_000)?;
        rest = rest.checked_add(parts[1].parse::<u64>().ok()?.checked_mul(60_000)?)?;
    } else if let Some(minutes) = parts.first() {
        rest = minutes.parse::<u64>().ok()?.checked_mul(scale)?;
    }
    total.checked_add(rest)
}

fn info_text(binary: &Path, bytes: &[u8], kind: FileKind) -> Option<String> {
    let directory = tempfile::tempdir().ok()?;
    let input_name = format!("input.{}", extension_of(kind));
    let input_path = directory.path().join(&input_name);
    fs::write(&input_path, bytes).ok()?;
    // The child writes to a file, not to a pipe. A module with a long song
    // message would fill a pipe and block the child until the timeout.
    let output_path = directory.path().join("info.txt");
    let output = fs::File::create(&output_path).ok()?;
    let mut child = Command::new(binary)
        .current_dir(directory.path())
        .args(["--info", "--banner", "0", &input_name])
        .stdin(Stdio::null())
        .stdout(Stdio::from(output))
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    match child.wait_timeout(INFO_TIMEOUT).ok()? {
        Some(status) if status.success() => {}
        Some(_) => return None,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
    }
    // The keys are in the first lines. The read stops at INFO_LIMIT, so a long
    // song message costs no memory.
    use std::io::Read as _;
    let mut text = Vec::new();
    fs::File::open(&output_path)
        .ok()?
        .take(INFO_LIMIT)
        .read_to_end(&mut text)
        .ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

fn extension_of(kind: FileKind) -> &'static str {
    match kind {
        FileKind::It => "it",
        FileKind::Mptm => "mptm",
        FileKind::Xm => "xm",
        FileKind::Mod => "mod",
        FileKind::S3m => "s3m",
        FileKind::Mtm => "mtm",
        FileKind::SixSixNine => "669",
        FileKind::Far => "far",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The exact output of the pinned sidecar for a MOD, as the research
    /// measured it.
    const INFO: &str = "Filename...: a.mod
Size.......: 2364B
Type.......: mod (ProTracker MOD (M.K.))
Tracker....: Generic ProTracker or compatible
Title......: Midnight ferry
Duration...: 00:07.680
Subsongs...: 1
Channels...: 4
Orders.....: 1
Patterns...: 1
Instruments: 0
Samples....: 31
";

    #[test]
    fn the_pinned_info_output_is_parsed() {
        let facts = parse_info(INFO);
        assert_eq!(facts.duration_ms, Some(7_680));
        assert_eq!(facts.channels, Some(4));
        assert_eq!(facts.orders, Some(1));
        assert_eq!(facts.patterns, Some(1));
        assert_eq!(facts.instruments, Some(0));
        assert_eq!(facts.samples, Some(31));
        // The title and the tracker name are never facts that this app keeps.
        assert!(!format!("{facts:?}").contains("Midnight"));
    }

    #[test]
    fn an_hour_long_module_keeps_its_length() {
        assert_eq!(
            parse_info("Duration...: 01:02:03.500").duration_ms,
            Some(3_723_500)
        );
    }

    #[test]
    fn a_moved_or_missing_key_leaves_the_fact_empty() {
        let facts = parse_info("Duration: not a time\nPatterns: many\nChannels...: 4\n");
        assert_eq!(facts.duration_ms, None);
        assert_eq!(facts.patterns, None);
        assert_eq!(facts.channels, Some(4));
        assert_eq!(facts.orders, None);
    }

    #[test]
    fn an_empty_document_has_no_facts() {
        assert_eq!(parse_info(""), InfoFacts::default());
    }

    // TODO(scenario): A file that the bot could not fully measure shows only what it measured (D-102, proposal pending approval)
    #[test]
    fn a_missing_sidecar_keeps_the_facts_that_need_no_sidecar() {
        let bytes = mod_bytes(&["kick", "snare"], 1);
        for binary in [None, Some(Path::new("/nonexistent/openmpt123"))] {
            let facts = module_facts(binary, &bytes, FileKind::Mod).expect("the size is known");
            assert_eq!(facts.size, Some(bytes.len() as u64));
            assert_eq!(facts.samples, Some(2));
            let names: Vec<&str> = facts
                .sample_list
                .as_ref()
                .expect("a MOD gives its samples")
                .iter()
                .map(|sample| sample.name.as_str())
                .collect();
            assert_eq!(names, ["kick", "snare"]);
            // No sidecar, so no length and no shape: never a guessed number.
            assert_eq!(facts.duration_ms, None);
            assert_eq!(facts.patterns, None);
            assert_eq!(facts.orders, None);
        }
    }

    #[test]
    fn a_wav_has_no_module_facts() {
        assert_eq!(module_facts(None, b"RIFF", FileKind::Wav), None);
    }

    /// A MOD with the named samples, each 8 bytes long, and the given number
    /// of 64-row patterns. The sidecar and `module_profile` read it.
    fn mod_bytes(sample_names: &[&str], pattern_count: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; 20 + 31 * 30];
        bytes[..4].copy_from_slice(b"test");
        for (index, name) in sample_names.iter().enumerate() {
            let header = 20 + index * 30;
            bytes[header..header + name.len()].copy_from_slice(name.as_bytes());
            // Length in 16-bit words: 8 bytes.
            bytes[header + 22..header + 24].copy_from_slice(&4u16.to_be_bytes());
        }
        bytes.extend_from_slice(&[pattern_count as u8, 0]);
        bytes.resize(1084, 0);
        for index in 1..pattern_count {
            bytes[20 + 31 * 30 + 2 + index] = index as u8;
        }
        bytes[1080..1084].copy_from_slice(b"M.K.");
        bytes.resize(
            1084 + pattern_count * 64 * 4 * 4 + sample_names.len() * 8,
            0,
        );
        bytes
    }

    // TODO(scenario): The host sees what one edit changed (D-102, proposal pending approval)
    #[test]
    fn a_real_module_gives_its_length_and_shape() {
        let binary = match crate::executable_on_path() {
            Some(binary) => binary,
            None => return,
        };
        let bytes = mod_bytes(&["kick"], 1);
        let facts =
            module_facts(Some(&binary), &bytes, FileKind::Mod).expect("the sidecar reads it");
        assert!(facts.duration_ms.is_some(), "{facts:?}");
        assert_eq!(facts.patterns, Some(1), "{facts:?}");
        assert_eq!(facts.orders, Some(1), "{facts:?}");
        assert_eq!(facts.channels, Some(4), "{facts:?}");
        // The slot count is 31. The profile counts the one sample with audio.
        assert_eq!(facts.samples, Some(1), "{facts:?}");
        let samples = facts.sample_list.expect("a MOD gives its samples");
        assert_eq!(samples[0].name, "kick");
    }
}
