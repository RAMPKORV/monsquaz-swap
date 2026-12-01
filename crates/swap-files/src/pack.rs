//! Pack baseline and seed intake report (MSW-124).
//!
//! The starter pack is the baseline. A seed is compared with the pack that the
//! host uploaded at setup. A difference is a **review mark** for the host, never
//! a refusal: an added instrument or an altered sample can be intentional. Only
//! an unreadable or unknown file is refused, and the file policy owns that path
//! (MSW-200). The report is host-only. It never reaches a participant.

use std::collections::BTreeSet;
use std::io::{Cursor, Read};

use crate::policy::{FileKind, MODULE_EXTENSIONS, detect_kind, sha256_hex};

/// Bound the pack zip before this module reads it. The upload already checked
/// the archive; this second bound keeps a restored pack from a huge entry.
const MAX_ZIP_ENTRIES: usize = 100;
const MAX_ZIP_ENTRY_BYTES: u64 = 64 * 1024 * 1024;

const SAMPLE_EXTENSIONS: &[&str] = &["wav", "flac", "mp3", "ogg"];

/// One sample inside a module. The hash covers the stored sample bytes, so an
/// equal name with different audio is an altered sample.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SampleInfo {
    pub name: String,
    pub length: u32,
    pub sha256: String,
}

/// What a module holds: its type, its instrument names, and its samples.
/// `module_profile` returns `None` for a format or a header that this module
/// cannot read. A `None` profile is "not knowable", never a review mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleProfile {
    pub kind: FileKind,
    pub instruments: Vec<String>,
    pub samples: Vec<SampleInfo>,
}

/// The pack baseline for one event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackBaseline {
    /// The pack's module type. `None` when the pack holds samples only, so the
    /// type is not knowable.
    pub kind: Option<FileKind>,
    pub instruments: Vec<String>,
    /// Samples of the template module, when the pack holds one.
    pub samples: Vec<SampleInfo>,
    /// Sample file names in the pack zip, without the extension.
    pub sample_names: BTreeSet<String>,
}

impl PackBaseline {
    fn sample_named(&self, name: &str) -> Option<&SampleInfo> {
        self.samples.iter().find(|sample| sample.name == name)
    }
}

/// Why one seed needs the host's eye.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewReason {
    /// The seed is not the pack's module type.
    DifferentType {
        expected: FileKind,
        actual: FileKind,
    },
    /// The seed has an instrument that the pack does not have.
    AddedInstrument { name: String },
    /// The seed has a sample name that the pack does not have.
    AddedSample { name: String },
    /// The seed has a pack sample name with different audio.
    AlteredSample { name: String },
}

impl ReviewReason {
    /// The sentence that the card and the audit log show.
    pub fn sentence(&self) -> String {
        match self {
            Self::DifferentType { expected, actual } => format!(
                "The seed is a {} file, but the starter pack is {}.",
                extension_label(*actual),
                extension_label(*expected)
            ),
            Self::AddedInstrument { name } => {
                format!("The seed adds the instrument \"{name}\".")
            }
            Self::AddedSample { name } => format!("The seed adds the sample \"{name}\"."),
            Self::AlteredSample { name } => {
                format!("The sample \"{name}\" is not the starter pack sample.")
            }
        }
    }

    /// One line that tells the host what to do.
    pub fn fix(&self) -> &'static str {
        match self {
            Self::DifferentType { .. } => "Ask the person to export from the starter pack file.",
            Self::AddedInstrument { .. } => {
                "Keep it if the person meant to add it, or ask for the pack only."
            }
            Self::AddedSample { .. } => {
                "Keep it if the person meant to add it, or ask for the pack only."
            }
            Self::AlteredSample { .. } => "Ask the person to use the pack sample unchanged.",
        }
    }
}

fn extension_label(kind: FileKind) -> &'static str {
    match kind {
        FileKind::It => ".it",
        FileKind::Mptm => ".mptm",
        FileKind::Xm => ".xm",
        FileKind::Mod => ".mod",
        FileKind::S3m => ".s3m",
        FileKind::Mtm => ".mtm",
        FileKind::SixSixNine => ".669",
        FileKind::Far => ".far",
        FileKind::Wav => ".wav",
        FileKind::Flac => ".flac",
        FileKind::Mp3 => ".mp3",
        FileKind::Ogg => ".ogg",
        FileKind::Zip => ".zip",
        FileKind::Unknown => "an unknown",
    }
}

/// The intake report for one seed. An empty report is the normal case.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackReport {
    pub flags: Vec<ReviewReason>,
}

impl PackReport {
    pub fn is_clean(&self) -> bool {
        self.flags.is_empty()
    }

    pub fn needs_review(&self) -> bool {
        !self.is_clean()
    }

    /// The reasons as card sentences.
    pub fn reasons(&self) -> Vec<String> {
        self.flags.iter().map(ReviewReason::sentence).collect()
    }

    /// The one-line fix for the host. A report with several flags shows the
    /// first fix; every flag carries its own sentence.
    pub fn fix(&self) -> String {
        self.flags
            .first()
            .map(|flag| flag.fix().to_string())
            .unwrap_or_default()
    }
}

/// Compare a seed with the pack baseline. This is a report, not a gate. A
/// difference is a review mark; a seed that matches the baseline is clean.
pub fn intake_report(baseline: &PackBaseline, seed: &ModuleProfile) -> PackReport {
    if let Some(expected) = baseline.kind
        && seed.kind != expected
    {
        return PackReport {
            flags: vec![ReviewReason::DifferentType {
                expected,
                actual: seed.kind,
            }],
        };
    }
    let mut flags = Vec::new();
    for instrument in &seed.instruments {
        if !baseline.instruments.contains(instrument) {
            flags.push(ReviewReason::AddedInstrument {
                name: instrument.clone(),
            });
        }
    }
    for sample in &seed.samples {
        if sample.name.is_empty() || sample.length == 0 {
            continue;
        }
        match baseline.sample_named(&sample.name) {
            Some(known) => {
                if known.length != sample.length || known.sha256 != sample.sha256 {
                    flags.push(ReviewReason::AlteredSample {
                        name: sample.name.clone(),
                    });
                }
            }
            None if baseline.sample_names.contains(&sample.name) => {}
            None => flags.push(ReviewReason::AddedSample {
                name: sample.name.clone(),
            }),
        }
    }
    PackReport { flags }
}

/// The baseline of the pack that the host uploaded at setup. A module pack is
/// its own baseline. A zip pack uses the one module inside it and its sample
/// file names. `None` means this pack cannot be a baseline: a reference track
/// asks for style, not for the pack audio.
pub fn pack_baseline(filename: &str, bytes: &[u8]) -> Option<PackBaseline> {
    let extension = extension_of(filename);
    let kind = detect_kind(bytes, &extension);
    if kind.is_module() {
        let profile = module_profile(bytes, kind)?;
        return Some(PackBaseline {
            kind: Some(kind),
            instruments: profile.instruments,
            samples: profile.samples,
            sample_names: BTreeSet::new(),
        });
    }
    if kind != FileKind::Zip {
        return None;
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut module: Option<ModuleProfile> = None;
    let mut sample_names = BTreeSet::new();
    for index in 0..archive.len().min(MAX_ZIP_ENTRIES) {
        let mut entry = archive.by_index(index).ok()?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().ok()?.to_string();
        let entry_extension = extension_of(&name);
        if MODULE_EXTENSIONS.contains(&entry_extension.as_str()) {
            if module.is_some() {
                continue;
            }
            let mut data = Vec::new();
            entry
                .by_ref()
                .take(MAX_ZIP_ENTRY_BYTES)
                .read_to_end(&mut data)
                .ok()?;
            let module_kind = detect_kind(&data, &entry_extension);
            module = module_profile(&data, module_kind);
        } else if SAMPLE_EXTENSIONS.contains(&entry_extension.as_str())
            && let Some(stem) = file_stem(&name)
        {
            sample_names.insert(stem);
        }
    }
    let module = module.unwrap_or(ModuleProfile {
        kind: FileKind::Unknown,
        instruments: Vec::new(),
        samples: Vec::new(),
    });
    let kind = (module.kind != FileKind::Unknown).then_some(module.kind);
    if kind.is_none() && sample_names.is_empty() {
        return None;
    }
    Some(PackBaseline {
        kind,
        instruments: module.instruments,
        samples: module.samples,
        sample_names,
    })
}

/// Read the instruments and samples of a module. Only the formats that this
/// module reads return `Some`; the other kinds are not knowable here.
pub fn module_profile(bytes: &[u8], kind: FileKind) -> Option<ModuleProfile> {
    match kind {
        FileKind::It | FileKind::Mptm => it_profile(bytes, kind),
        FileKind::Xm => xm_profile(bytes),
        FileKind::Mod => mod_profile(bytes),
        _ => None,
    }
}

fn it_profile(bytes: &[u8], kind: FileKind) -> Option<ModuleProfile> {
    if bytes.len() < 0xC0 || &bytes[..4] != b"IMPM" {
        return None;
    }
    let orders = u16_at(bytes, 0x20)? as usize;
    let instruments = u16_at(bytes, 0x22)? as usize;
    let samples = u16_at(bytes, 0x24)? as usize;
    let patterns = u16_at(bytes, 0x26)? as usize;
    let instrument_table = 0xC0usize.checked_add(orders)?;
    let sample_table = instrument_table.checked_add(instruments.checked_mul(4)?)?;
    let pattern_table = sample_table.checked_add(samples.checked_mul(4)?)?;
    let end = pattern_table.checked_add(patterns.checked_mul(4)?)?;
    if end > bytes.len() {
        return None;
    }
    let mut instrument_names = BTreeSet::new();
    for index in 0..instruments {
        let offset = u32_at(bytes, instrument_table + index * 4)? as usize;
        if offset == 0 {
            continue;
        }
        let name = read_name(bytes, offset.checked_add(0x20)?, 26)?;
        if !name.is_empty() {
            instrument_names.insert(name);
        }
    }
    let mut sample_list = Vec::new();
    for index in 0..samples {
        let offset = u32_at(bytes, sample_table + index * 4)? as usize;
        if offset == 0 {
            continue;
        }
        let Some(sample) = it_sample(bytes, offset)? else {
            continue;
        };
        sample_list.push(sample);
    }
    Some(ModuleProfile {
        kind,
        instruments: instrument_names.into_iter().collect(),
        samples: sample_list,
    })
}

fn it_sample(bytes: &[u8], offset: usize) -> Option<Option<SampleInfo>> {
    if bytes.get(offset..offset.checked_add(4)?)? != b"IMPS" {
        return None;
    }
    let name = read_name(bytes, offset.checked_add(0x20)?, 26)?;
    let length = u32_at(bytes, offset.checked_add(0x30)?)?;
    let flags = *bytes.get(offset.checked_add(0x12)?)?;
    // Bit 3 marks a compressed sample. Its stored bytes are not the audio, so
    // the hash would be meaningless.
    if flags & 0x08 != 0 {
        return Some(None);
    }
    let pointer = u32_at(bytes, offset.checked_add(0x48)?)? as usize;
    let stored = if flags & 0x02 != 0 {
        (length as usize).checked_mul(2)?
    } else {
        length as usize
    };
    let data = bytes.get(pointer..pointer.checked_add(stored)?)?;
    Some(Some(SampleInfo {
        name,
        length,
        sha256: sha256_hex(data),
    }))
}

fn xm_profile(bytes: &[u8]) -> Option<ModuleProfile> {
    if bytes.len() < 60 || &bytes[..17] != b"Extended Module: " {
        return None;
    }
    let header_size = u32_at(bytes, 60)? as usize;
    let patterns = u16_at(bytes, 70)? as usize;
    let instruments = u16_at(bytes, 72)? as usize;
    let mut cursor = 60usize.checked_add(header_size)?;
    for _ in 0..patterns {
        let length = u32_at(bytes, cursor)? as usize;
        if length < 9 {
            return None;
        }
        let packed = u16_at(bytes, cursor.checked_add(7)?)? as usize;
        cursor = cursor.checked_add(length)?.checked_add(packed)?;
        if cursor > bytes.len() {
            return None;
        }
    }
    let mut instrument_names = BTreeSet::new();
    let mut sample_list = Vec::new();
    for _ in 0..instruments {
        let size = u32_at(bytes, cursor)? as usize;
        if size < 33 {
            return None;
        }
        let end = cursor.checked_add(size)?;
        if end > bytes.len() {
            return None;
        }
        let name = read_name(bytes, cursor.checked_add(4)?, 22)?;
        if !name.is_empty() {
            instrument_names.insert(name);
        }
        let count = u16_at(bytes, cursor.checked_add(27)?)? as usize;
        let header_size = u32_at(bytes, cursor.checked_add(29)?)? as usize;
        if count > 0 && header_size < 40 {
            return None;
        }
        // The sample headers sit inside the instrument header; their audio
        // follows it, in the same order.
        let mut headers = Vec::with_capacity(count);
        let mut stored_total = 0usize;
        for index in 0..count {
            let header = cursor
                .checked_add(33)?
                .checked_add(index.checked_mul(header_size)?)?;
            let length = u32_at(bytes, header)?;
            let name = read_name(bytes, header.checked_add(18)?, 22)?;
            let sample_type = *bytes.get(header.checked_add(14)?)?;
            let stored = if sample_type & 0x10 != 0 {
                (length as usize).checked_mul(2)?
            } else {
                length as usize
            };
            stored_total = stored_total.checked_add(stored)?;
            headers.push((name, length, stored));
        }
        let data_start = end;
        let data_end = data_start.checked_add(stored_total)?;
        if data_end > bytes.len() {
            return None;
        }
        let mut offset = data_start;
        for (name, length, stored) in headers {
            let data = bytes.get(offset..offset.checked_add(stored)?)?;
            offset += stored;
            sample_list.push(SampleInfo {
                name,
                length,
                sha256: sha256_hex(data),
            });
        }
        cursor = data_end;
    }
    Some(ModuleProfile {
        kind: FileKind::Xm,
        instruments: instrument_names.into_iter().collect(),
        samples: sample_list,
    })
}

fn mod_profile(bytes: &[u8]) -> Option<ModuleProfile> {
    if bytes.len() < 1084 {
        return None;
    }
    let mut samples = Vec::new();
    let mut offset = 1084usize;
    for index in 0..31 {
        let header = 20 + index * 30;
        let name = read_name(bytes, header, 22)?;
        // A MOD stores the sample length in 16-bit words, big-endian.
        let words = u16_be_at(bytes, header.checked_add(22)?)?;
        let length = words as usize * 2;
        if length == 0 {
            continue;
        }
        let data = bytes.get(offset..offset.checked_add(length)?)?;
        offset = offset.checked_add(length)?;
        samples.push(SampleInfo {
            name,
            length: length as u32,
            sha256: sha256_hex(data),
        });
    }
    Some(ModuleProfile {
        kind: FileKind::Mod,
        instruments: Vec::new(),
        samples,
    })
}

/// A tracker name is zero-padded ASCII. An all-zero name is empty.
fn read_name(bytes: &[u8], offset: usize, length: usize) -> Option<String> {
    let end = offset.checked_add(length)?;
    let slice = bytes.get(offset..end)?;
    let name: String = slice
        .iter()
        .take_while(|byte| **byte != 0)
        .map(|byte| {
            if byte.is_ascii_graphic() || *byte == b' ' {
                *byte as char
            } else {
                ' '
            }
        })
        .collect();
    Some(name.trim().to_string())
}

fn extension_of(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default()
}

fn file_stem(name: &str) -> Option<String> {
    let base = name.rsplit(['/', '\\']).next()?;
    let stem = base.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(base);
    let stem = stem.trim().to_lowercase();
    (!stem.is_empty()).then_some(stem)
}

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn u16_be_at(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn sample(name: &str, hash: &str) -> SampleInfo {
        SampleInfo {
            name: name.to_string(),
            length: 4,
            sha256: hash.to_string(),
        }
    }

    fn baseline() -> PackBaseline {
        PackBaseline {
            kind: Some(FileKind::It),
            instruments: vec!["Bass".to_string()],
            samples: vec![sample("kick", "aaa")],
            sample_names: BTreeSet::new(),
        }
    }

    fn profile(instruments: &[&str], samples: Vec<SampleInfo>) -> ModuleProfile {
        ModuleProfile {
            kind: FileKind::It,
            instruments: instruments.iter().map(|name| name.to_string()).collect(),
            samples,
        }
    }

    #[test]
    fn a_seed_that_matches_the_baseline_is_clean() {
        let report = intake_report(
            &baseline(),
            &profile(&["Bass"], vec![sample("kick", "aaa")]),
        );
        assert!(report.is_clean());
        assert!(!report.needs_review());
    }

    #[test]
    fn an_added_instrument_is_a_review_mark() {
        let report = intake_report(
            &baseline(),
            &profile(&["Bass", "Lead"], vec![sample("kick", "aaa")]),
        );
        assert!(report.needs_review());
        assert_eq!(
            report.flags,
            vec![ReviewReason::AddedInstrument {
                name: "Lead".to_string()
            }]
        );
        assert!(
            report.reasons()[0].contains("Lead"),
            "the reason names the instrument"
        );
        assert!(!report.fix().is_empty());
    }

    #[test]
    fn an_altered_sample_is_a_review_mark() {
        let report = intake_report(
            &baseline(),
            &profile(&["Bass"], vec![sample("kick", "bbb")]),
        );
        assert_eq!(
            report.flags,
            vec![ReviewReason::AlteredSample {
                name: "kick".to_string()
            }]
        );
    }

    #[test]
    fn a_sample_with_a_new_name_is_a_review_mark() {
        let report = intake_report(&baseline(), &profile(&[], vec![sample("snare", "bbb")]));
        assert_eq!(
            report.flags,
            vec![ReviewReason::AddedSample {
                name: "snare".to_string()
            }]
        );
    }

    #[test]
    fn a_pack_sample_file_name_accepts_the_sample_without_content_compare() {
        let mut pack = baseline();
        pack.samples = Vec::new();
        pack.sample_names.insert("kick".to_string());
        let report = intake_report(&pack, &profile(&[], vec![sample("kick", "anything")]));
        assert!(report.is_clean());
    }

    #[test]
    fn a_different_module_type_is_a_review_mark() {
        let mut seed = profile(&[], Vec::new());
        seed.kind = FileKind::Xm;
        let report = intake_report(&baseline(), &seed);
        assert_eq!(
            report.flags,
            vec![ReviewReason::DifferentType {
                expected: FileKind::It,
                actual: FileKind::Xm
            }]
        );
        assert!(report.reasons()[0].contains(".xm"));
    }

    #[test]
    fn an_unreadable_profile_is_not_knowable_and_not_a_mark() {
        assert!(module_profile(b"not a module", FileKind::It).is_none());
        assert!(module_profile(b"not a module", FileKind::Unknown).is_none());
        assert!(pack_baseline("pack.wav", b"RIFF").is_none());
    }

    // ---- fixtures -------------------------------------------------------

    fn it_module(instruments: &[&str], samples: &[(&str, &[u8])]) -> Vec<u8> {
        let sample_data_start = 0x800usize;
        let mut bytes = vec![0u8; sample_data_start];
        bytes[..4].copy_from_slice(b"IMPM");
        bytes[0x20..0x22].copy_from_slice(&1u16.to_le_bytes()); // orders
        bytes[0x22..0x24].copy_from_slice(&(instruments.len() as u16).to_le_bytes());
        bytes[0x24..0x26].copy_from_slice(&(samples.len() as u16).to_le_bytes());
        let instrument_table = 0xC0 + 1;
        let sample_table = instrument_table + instruments.len() * 4;
        for (index, name) in instruments.iter().enumerate() {
            let offset = 0x400 + index * 0x100;
            bytes[instrument_table + index * 4..instrument_table + index * 4 + 4]
                .copy_from_slice(&(offset as u32).to_le_bytes());
            bytes[offset..offset + 4].copy_from_slice(b"IMPI");
            let mut padded = [0u8; 26];
            let raw = name.as_bytes();
            padded[..raw.len()].copy_from_slice(raw);
            bytes[offset + 0x20..offset + 0x3A].copy_from_slice(&padded);
        }
        let mut data_offset = sample_data_start;
        for (index, (name, data)) in samples.iter().enumerate() {
            let offset = 0x600 + index * 0x100;
            bytes[sample_table + index * 4..sample_table + index * 4 + 4]
                .copy_from_slice(&(offset as u32).to_le_bytes());
            bytes[offset..offset + 4].copy_from_slice(b"IMPS");
            let mut padded = [0u8; 26];
            let raw = name.as_bytes();
            padded[..raw.len()].copy_from_slice(raw);
            bytes[offset + 0x20..offset + 0x3A].copy_from_slice(&padded);
            bytes[offset + 0x30..offset + 0x34].copy_from_slice(&(data.len() as u32).to_le_bytes());
            bytes[offset + 0x48..offset + 0x4C]
                .copy_from_slice(&(data_offset as u32).to_le_bytes());
            bytes.resize(data_offset + data.len(), 0);
            bytes[data_offset..data_offset + data.len()].copy_from_slice(data);
            data_offset += data.len();
        }
        bytes
    }

    fn xm_module(instrument: &str, sample_name: &str, data: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0u8; 80];
        bytes[..17].copy_from_slice(b"Extended Module: ");
        bytes[60..64].copy_from_slice(&276u32.to_le_bytes());
        bytes[70..72].copy_from_slice(&0u16.to_le_bytes()); // patterns
        bytes[72..74].copy_from_slice(&1u16.to_le_bytes()); // instruments
        let instrument_offset = 336usize;
        let size = 33 + 40;
        bytes.resize(instrument_offset + size, 0);
        bytes[instrument_offset..instrument_offset + 4]
            .copy_from_slice(&(size as u32).to_le_bytes());
        let mut padded = [0u8; 22];
        padded[..instrument.len()].copy_from_slice(instrument.as_bytes());
        bytes[instrument_offset + 4..instrument_offset + 26].copy_from_slice(&padded);
        bytes[instrument_offset + 27..instrument_offset + 29].copy_from_slice(&1u16.to_le_bytes());
        bytes[instrument_offset + 29..instrument_offset + 33].copy_from_slice(&40u32.to_le_bytes());
        let header = instrument_offset + 33;
        bytes[header..header + 4].copy_from_slice(&(data.len() as u32).to_le_bytes());
        let mut padded = [0u8; 22];
        padded[..sample_name.len()].copy_from_slice(sample_name.as_bytes());
        bytes[header + 18..header + 40].copy_from_slice(&padded);
        bytes.extend_from_slice(data);
        bytes
    }

    fn mod_module(sample_name: &str, data: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0u8; 1084];
        bytes[20..20 + sample_name.len()].copy_from_slice(sample_name.as_bytes());
        let words = (data.len() / 2) as u16;
        bytes[20 + 22..20 + 24].copy_from_slice(&words.to_be_bytes());
        bytes[1080..1084].copy_from_slice(b"M.K.");
        bytes.extend_from_slice(data);
        bytes
    }

    #[test]
    fn an_it_module_reports_its_instruments_and_sample_hashes() {
        let bytes = it_module(&["Bass"], &[("kick", b"1234")]);
        let profile = module_profile(&bytes, FileKind::It).unwrap();
        assert_eq!(profile.instruments, vec!["Bass".to_string()]);
        assert_eq!(profile.samples.len(), 1);
        assert_eq!(profile.samples[0].name, "kick");
        assert_eq!(profile.samples[0].length, 4);
        assert_eq!(profile.samples[0].sha256, sha256_hex(b"1234"));
    }

    #[test]
    fn an_xm_module_reports_its_instrument_and_sample() {
        let bytes = xm_module("Lead", "snare", b"abcdef");
        let profile = module_profile(&bytes, FileKind::Xm).unwrap();
        assert_eq!(profile.instruments, vec!["Lead".to_string()]);
        assert_eq!(profile.samples.len(), 1);
        assert_eq!(profile.samples[0].name, "snare");
        assert_eq!(profile.samples[0].sha256, sha256_hex(b"abcdef"));
    }

    #[test]
    fn a_mod_module_reports_its_samples() {
        let bytes = mod_module("kick", b"1234");
        let profile = module_profile(&bytes, FileKind::Mod).unwrap();
        assert_eq!(profile.samples.len(), 1);
        assert_eq!(profile.samples[0].name, "kick");
        assert_eq!(profile.samples[0].sha256, sha256_hex(b"1234"));
    }

    #[test]
    fn a_module_pack_is_its_own_baseline() {
        let bytes = it_module(&["Bass"], &[("kick", b"1234")]);
        let baseline = pack_baseline("template.it", &bytes).unwrap();
        assert_eq!(baseline.kind, Some(FileKind::It));
        assert_eq!(baseline.instruments, vec!["Bass".to_string()]);
        assert_eq!(baseline.samples.len(), 1);
        let seed = module_profile(&bytes, FileKind::It).unwrap();
        assert!(intake_report(&baseline, &seed).is_clean());
    }

    #[test]
    fn an_edited_template_seed_is_reported_against_the_pack() {
        let pack = it_module(&["Bass"], &[("kick", b"1234")]);
        let baseline = pack_baseline("template.it", &pack).unwrap();
        let seed = it_module(&["Bass", "Lead"], &[("kick", b"1234")]);
        let report = intake_report(&baseline, &module_profile(&seed, FileKind::It).unwrap());
        assert_eq!(
            report.flags,
            vec![ReviewReason::AddedInstrument {
                name: "Lead".to_string()
            }]
        );
    }

    #[test]
    fn a_samples_only_zip_compares_names_and_not_the_module_type() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file("kick.wav", options).unwrap();
            writer.write_all(b"whatever").unwrap();
            writer.finish().unwrap();
        }
        let bytes = cursor.into_inner();
        let baseline = pack_baseline("samples.zip", &bytes).unwrap();
        assert_eq!(baseline.kind, None);
        let known = profile(&[], vec![sample("kick", "anything")]);
        assert!(intake_report(&baseline, &known).is_clean());
        let added = profile(&[], vec![sample("snare", "anything")]);
        assert_eq!(
            intake_report(&baseline, &added).flags,
            vec![ReviewReason::AddedSample {
                name: "snare".to_string()
            }]
        );
    }

    #[test]
    fn a_zip_pack_uses_its_module_and_sample_names() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file("samples/kick.wav", options).unwrap();
            writer.write_all(b"whatever").unwrap();
            writer.start_file("template.it", options).unwrap();
            writer
                .write_all(&it_module(&["Bass"], &[("kick", b"1234")]))
                .unwrap();
            writer.finish().unwrap();
        }
        let bytes = cursor.into_inner();
        let baseline = pack_baseline("pack.zip", &bytes).unwrap();
        assert_eq!(baseline.kind, Some(FileKind::It));
        assert!(baseline.sample_names.contains("kick"));
        assert_eq!(baseline.instruments, vec!["Bass".to_string()]);
    }

    proptest::proptest! {
        #[test]
        fn reading_a_profile_of_arbitrary_bytes_never_panics(
            bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..4096),
            kind_index in 0usize..4,
        ) {
            let kinds = [FileKind::It, FileKind::Mptm, FileKind::Xm, FileKind::Mod];
            let _ = module_profile(&bytes, kinds[kind_index]);
        }
    }
}
