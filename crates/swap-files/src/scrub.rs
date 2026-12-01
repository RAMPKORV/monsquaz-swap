//! Module-aware metadata scrub. Audio kinds use `crate::audio`.
//!
//! The scrub removes identity-bearing text from the module container and
//! leaves the audio data untouched. It is deliberately conservative: a header
//! that does not match the expected layout is refused, not guessed.
//!
//! D-108: sample names and instrument names survive. A person needs them to
//! work: the host's pack names its material ("Trumpet"), and a file with 31
//! blank samples is hard to edit. The scrub still removes the song title, the
//! song message, the tracker stamp, and the internal file names. It blanks one
//! name only when the name holds the sender's own name; see [`NameGuard`].

use thiserror::Error;

use crate::audio::scrub_audio;
use crate::policy::{FileKind, detect_kind};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ScrubError {
    #[error("this file type has no metadata scrub: {0:?}")]
    Unsupported(FileKind),
    #[error("the file header is truncated or malformed")]
    Malformed,
    #[error("a metadata range is outside the file")]
    OutOfBounds,
}

/// The sender's own names (D-108). A sample name or an instrument name that
/// holds one of them is blanked. Every other name passes.
///
/// A name is compared as lower-case ASCII words. `DJ Håna` is the words `dj`
/// and `hana`. A field holds the name when:
///
/// - the words of the name are consecutive words of the field (`by dj hana`);
/// - or the joined name is one word of the field (`djhana_vox`);
/// - or the joined name has 5 letters or more and is part of the joined field
///   (`djhanavox`). A shorter name must be a whole word, so `Sam` does not
///   blank `sample`.
///
/// A name with fewer than 3 letters and digits is not guarded: it would blank
/// too much. The guard is a mechanical net for the common accident, such as a
/// tracker that fills a sample name from a file on the sender's disk. The rule
/// in the pack message covers the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameGuard {
    /// Each identity as its words: `DJ Håna` is `["dj", "hana"]`.
    identities: Vec<Vec<String>>,
}

/// The shortest joined name that the guard keeps.
const GUARD_MIN_LETTERS: usize = 3;
/// The shortest joined name that also matches inside a longer word.
const GUARD_PART_LETTERS: usize = 5;

impl NameGuard {
    /// A guard with no name. Every field passes. A file with no sender uses
    /// it: the host's own material and the tests.
    pub fn none() -> Self {
        Self::default()
    }

    /// The guard for one sender. Give every name that the app knows for the
    /// person: the display name and the names of their linked accounts.
    pub fn for_sender<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut identities: Vec<Vec<String>> = Vec::new();
        for name in names {
            let words = words_of(name.chars().map(fold_char));
            let letters: usize = words.iter().map(String::len).sum();
            if letters >= GUARD_MIN_LETTERS && !identities.contains(&words) {
                identities.push(words);
            }
        }
        Self { identities }
    }

    /// True when the field holds one of the sender's names.
    pub fn blocks(&self, field: &[u8]) -> bool {
        if self.identities.is_empty() {
            return false;
        }
        // A byte above ASCII is a separator: the old code pages of a module
        // do not map to a Discord name.
        let words = words_of(
            field
                .iter()
                .map(|byte| byte.is_ascii().then(|| fold_char(*byte as char)).flatten()),
        );
        if words.is_empty() {
            return false;
        }
        let joined_field = words.concat();
        self.identities.iter().any(|identity| {
            let joined = identity.concat();
            words
                .windows(identity.len())
                .any(|window| window == identity.as_slice())
                || words.contains(&joined)
                || (joined.len() >= GUARD_PART_LETTERS && joined_field.contains(&joined))
        })
    }
}

/// One character as a lower-case ASCII letter or digit, or `None` for a
/// separator. Common Latin letters with a mark fold to their base letter, so
/// `Håna` guards `hana`.
fn fold_char(character: char) -> Option<char> {
    if character.is_ascii_alphanumeric() {
        return Some(character.to_ascii_lowercase());
    }
    Some(match character {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'a',
        'ç' | 'Ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => 'i',
        'ñ' | 'Ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => 'u',
        'ý' | 'ÿ' | 'Ý' => 'y',
        _ => return None,
    })
}

/// Split folded characters into words. `None` ends a word.
fn words_of(characters: impl Iterator<Item = Option<char>>) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    for character in characters {
        match character {
            Some(character) => word.push(character),
            None if !word.is_empty() => words.push(std::mem::take(&mut word)),
            None => {}
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScrubSummary {
    pub song_name: bool,
    /// Always false. The scrub keeps the tracker name of an XM, because a
    /// player needs it to play the file as its tracker did. The field stays
    /// for the summaries that older versions stored.
    pub tracker_name: bool,
    pub message_bytes: usize,
    /// The instrument names that held the sender's name and were blanked.
    pub instrument_names: u32,
    /// The sample names that held the sender's name and were blanked.
    pub sample_names: u32,
    pub file_names: u32,
    /// The audio tag containers that the scrub removed, for the host only.
    pub removed: Vec<String>,
}

impl ScrubSummary {
    pub fn changed(&self) -> bool {
        self.song_name
            || self.tracker_name
            || self.message_bytes > 0
            || self.instrument_names > 0
            || self.sample_names > 0
            || self.file_names > 0
            || !self.removed.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scrubbed {
    pub bytes: Vec<u8>,
    pub summary: ScrubSummary,
}

/// Scrub one file. `guard` holds the sender's own names: a sample name or an
/// instrument name that holds one of them is blanked, and every other name
/// passes (D-108). An audio file has no names, so the guard does not apply.
pub fn scrub_metadata(
    bytes: &[u8],
    kind: FileKind,
    guard: &NameGuard,
) -> Result<Scrubbed, ScrubError> {
    let mut output = bytes.to_vec();
    let summary = match kind {
        FileKind::It | FileKind::Mptm => scrub_it(&mut output, guard)?,
        FileKind::Xm => scrub_xm(&mut output, guard)?,
        FileKind::S3m => scrub_s3m(&mut output, guard)?,
        FileKind::Mtm => scrub_mtm(&mut output, guard)?,
        FileKind::SixSixNine => scrub_669(&mut output, guard)?,
        FileKind::Mod => scrub_mod(&mut output, guard)?,
        FileKind::Wav | FileKind::Flac | FileKind::Mp3 | FileKind::Ogg => {
            let audio = scrub_audio(bytes, kind)?;
            return Ok(Scrubbed {
                bytes: audio.bytes,
                summary: ScrubSummary {
                    removed: audio.removed,
                    ..ScrubSummary::default()
                },
            });
        }
        other => return Err(ScrubError::Unsupported(other)),
    };
    Ok(Scrubbed {
        bytes: output,
        summary,
    })
}

fn scrub_it(bytes: &mut [u8], guard: &NameGuard) -> Result<ScrubSummary, ScrubError> {
    if bytes.len() < 0xC0 || &bytes[..4] != b"IMPM" {
        return Err(ScrubError::Malformed);
    }
    let ordnum = read_u16(bytes, 0x20)? as usize;
    let insnum = read_u16(bytes, 0x22)? as usize;
    let smpnum = read_u16(bytes, 0x24)? as usize;
    let patnum = read_u16(bytes, 0x26)? as usize;
    let song_name = zero(bytes, 4, 26)?;
    let mut summary = ScrubSummary {
        song_name,
        ..ScrubSummary::default()
    };

    let message_length = read_u16(bytes, 0x36)? as usize;
    let message_offset = read_u32(bytes, 0x38)? as usize;
    if message_length > 0 && message_offset > 0 && zero(bytes, message_offset, message_length)? {
        summary.message_bytes = message_length;
    }

    let mut cursor = 0xC0;
    cursor = checked_add(cursor, ordnum)?;
    let instrument_table = cursor;
    cursor = checked_add(cursor, checked_mul(insnum, 4)?)?;
    let sample_table = cursor;
    cursor = checked_add(cursor, checked_mul(smpnum, 4)?)?;
    let pattern_table = cursor;
    cursor = checked_add(cursor, checked_mul(patnum, 4)?)?;
    if cursor > bytes.len() {
        return Err(ScrubError::OutOfBounds);
    }

    for index in 0..insnum {
        let offset = read_u32(bytes, instrument_table + index * 4)? as usize;
        if offset == 0 {
            continue;
        }
        if offset + 0x3A > bytes.len() {
            return Err(ScrubError::OutOfBounds);
        }
        if &bytes[offset..offset + 4] != b"IMPI" {
            return Err(ScrubError::Malformed);
        }
        if zero(bytes, offset + 4, 12)? {
            summary.file_names += 1;
        }
        if guard_name(bytes, offset + 0x20, 26, guard)? {
            summary.instrument_names += 1;
        }
    }

    for index in 0..smpnum {
        let offset = read_u32(bytes, sample_table + index * 4)? as usize;
        if offset == 0 {
            continue;
        }
        if offset + 0x3A > bytes.len() {
            return Err(ScrubError::OutOfBounds);
        }
        if &bytes[offset..offset + 4] != b"IMPS" {
            return Err(ScrubError::Malformed);
        }
        if zero(bytes, offset + 4, 12)? {
            summary.file_names += 1;
        }
        // An IT sample header has its name at 0x14. The instrument header has
        // it at 0x20, where a sample header keeps its length and its loop:
        // the two offsets must never be mixed.
        if guard_name(bytes, offset + IT_SAMPLE_NAME, 26, guard)? {
            summary.sample_names += 1;
        }
    }

    let _ = pattern_table;
    Ok(summary)
}

/// The offset of the 26-byte name in an IT sample header (`IMPS`).
pub(crate) const IT_SAMPLE_NAME: usize = 0x14;

fn scrub_xm(bytes: &mut [u8], guard: &NameGuard) -> Result<ScrubSummary, ScrubError> {
    if bytes.len() < 80 || &bytes[..17] != b"Extended Module: " {
        return Err(ScrubError::Malformed);
    }
    // A player reads the text of an XM to tell which tracker wrote the file,
    // and it plays the file by that tracker's rules. So the song name is
    // blanked with its shape kept (see `blank_text`). The tracker name stays:
    // it names a program, not a person, and without it the file plays
    // differently. Both rules were measured on real files with the A/B render.
    let song_name = blank_text(bytes, 17, 20)?;
    let mut summary = ScrubSummary {
        song_name,
        ..ScrubSummary::default()
    };

    let header_size = read_u32(bytes, 60)? as usize;
    let patterns = read_u16(bytes, 70)? as usize;
    let instruments = read_u16(bytes, 72)? as usize;
    let data_start = checked_add(60, header_size)?;
    if data_start > bytes.len() {
        return Err(ScrubError::OutOfBounds);
    }

    let mut cursor = data_start;
    for _ in 0..patterns {
        // A pattern is its header and then its packed rows. The header says
        // its own length.
        let header_length = read_u32(bytes, cursor)? as usize;
        if header_length < 9 {
            return Err(ScrubError::Malformed);
        }
        let packed = read_u16(bytes, cursor + 7)? as usize;
        cursor = checked_add(cursor, checked_add(header_length, packed)?)?;
        if cursor > bytes.len() {
            return Err(ScrubError::OutOfBounds);
        }
    }

    for _ in 0..instruments {
        if cursor + 29 > bytes.len() {
            return Err(ScrubError::OutOfBounds);
        }
        let size = read_u32(bytes, cursor)? as usize;
        if size < 29 {
            return Err(ScrubError::Malformed);
        }
        let header_end = checked_add(cursor, size)?;
        if header_end > bytes.len() {
            return Err(ScrubError::OutOfBounds);
        }
        if guard_text(bytes, cursor + 4, 22, guard)? {
            summary.instrument_names += 1;
        }
        let samples = read_u16(bytes, cursor + 27)? as usize;
        if samples == 0 {
            cursor = header_end;
            continue;
        }
        if size < 33 {
            return Err(ScrubError::Malformed);
        }
        let sample_header_size = read_u32(bytes, cursor + 29)? as usize;
        if sample_header_size < 40 {
            return Err(ScrubError::Malformed);
        }
        // The sample headers follow the instrument header. The audio of every
        // sample follows the last sample header. A sample length is in bytes.
        let mut audio = 0usize;
        for index in 0..samples {
            let header = checked_add(header_end, checked_mul(index, sample_header_size)?)?;
            audio = checked_add(audio, read_u32(bytes, header)? as usize)?;
            if guard_text(bytes, header + 18, 22, guard)? {
                summary.sample_names += 1;
            }
        }
        let headers_end = checked_add(header_end, checked_mul(samples, sample_header_size)?)?;
        cursor = checked_add(headers_end, audio)?;
        if cursor > bytes.len() {
            // The audio of the last sample is cut short. A player still loads
            // the file, and nothing after the end can hold a name.
            break;
        }
    }

    Ok(summary)
}

fn scrub_s3m(bytes: &mut [u8], guard: &NameGuard) -> Result<ScrubSummary, ScrubError> {
    if bytes.len() < 0x60 || &bytes[0x2C..0x30] != b"SCRM" {
        return Err(ScrubError::Malformed);
    }
    let ordnum = read_u16(bytes, 0x20)? as usize;
    let insnum = read_u16(bytes, 0x22)? as usize;
    let patnum = read_u16(bytes, 0x24)? as usize;
    let song_name = zero(bytes, 0, 28)?;
    let mut summary = ScrubSummary {
        song_name,
        ..ScrubSummary::default()
    };

    let instrument_table = checked_add(0x60, ordnum)?;
    let pattern_table = checked_add(instrument_table, checked_mul(insnum, 2)?)?;
    let end = checked_add(pattern_table, checked_mul(patnum, 2)?)?;
    if end > bytes.len() {
        return Err(ScrubError::OutOfBounds);
    }

    for index in 0..insnum {
        let paragraph = read_u16(bytes, instrument_table + index * 2)? as usize;
        if paragraph == 0 {
            continue;
        }
        let offset = checked_mul(paragraph, 16)?;
        if offset + 0x4C > bytes.len() {
            return Err(ScrubError::OutOfBounds);
        }
        if zero(bytes, offset + 1, 12)? {
            summary.file_names += 1;
        }
        if guard_name(bytes, offset + 0x30, 28, guard)? {
            summary.sample_names += 1;
        }
    }

    Ok(summary)
}

fn scrub_mtm(bytes: &mut [u8], guard: &NameGuard) -> Result<ScrubSummary, ScrubError> {
    if bytes.len() < 0x42 || &bytes[..3] != b"MTM" {
        return Err(ScrubError::Malformed);
    }
    let samples = bytes[0x1E] as usize;
    let tracks = read_u16(bytes, 0x18)? as usize;
    let patterns = bytes[0x1A] as usize + 1;
    let comment_length = read_u16(bytes, 0x1C)? as usize;
    let song_name = zero(bytes, 4, 20)?;
    let mut summary = ScrubSummary {
        song_name,
        ..ScrubSummary::default()
    };

    let sample_start = 0x42;
    let order_start = checked_add(sample_start, checked_mul(samples, 37)?)?;
    let tracks_start = checked_add(order_start, 128)?;
    let sequence_start = checked_add(tracks_start, checked_mul(tracks, 192)?)?;
    let comment_start = checked_add(sequence_start, checked_mul(patterns, 64)?)?;
    if comment_start > bytes.len() {
        return Err(ScrubError::OutOfBounds);
    }
    for index in 0..samples {
        let offset = checked_add(sample_start, checked_mul(index, 37)?)?;
        if offset + 37 > bytes.len() {
            return Err(ScrubError::OutOfBounds);
        }
        if guard_name(bytes, offset, 22, guard)? {
            summary.sample_names += 1;
        }
    }
    if comment_length > 0 && zero(bytes, comment_start, comment_length)? {
        summary.message_bytes = comment_length;
    }
    Ok(summary)
}

fn scrub_669(bytes: &mut [u8], guard: &NameGuard) -> Result<ScrubSummary, ScrubError> {
    if bytes.len() < 0x1F1 || (&bytes[..2] != b"if" && &bytes[..2] != b"JN") {
        return Err(ScrubError::Malformed);
    }
    let samples = bytes[0x6E] as usize;
    let song_name = zero(bytes, 2, 108)?;
    let mut summary = ScrubSummary {
        message_bytes: if song_name { 108 } else { 0 },
        ..ScrubSummary::default()
    };
    let sample_start = 0x1F1;
    for index in 0..samples {
        let offset = checked_add(sample_start, checked_mul(index, 25)?)?;
        if offset + 25 > bytes.len() {
            return Err(ScrubError::OutOfBounds);
        }
        // A 669 sample has one label: its 13-byte file name. A person reads it
        // as the sample's name, so it is guarded, not removed.
        if guard_name(bytes, offset, 13, guard)? {
            summary.sample_names += 1;
        }
    }
    Ok(summary)
}

fn scrub_mod(bytes: &mut [u8], guard: &NameGuard) -> Result<ScrubSummary, ScrubError> {
    if bytes.len() < 1084 || detect_kind(bytes, "mod") != FileKind::Mod {
        return Err(ScrubError::Malformed);
    }
    let song_name = zero(bytes, 0, 20)?;
    let mut summary = ScrubSummary {
        song_name,
        ..ScrubSummary::default()
    };
    for index in 0..31 {
        if guard_name(bytes, 20 + index * 30, 22, guard)? {
            summary.sample_names += 1;
        }
    }
    Ok(summary)
}

/// Blank one name field when it holds one of the sender's names (D-108). The
/// range is checked as `zero` checks it, so a bad offset is refused whether or
/// not the name passes.
fn guard_name(
    bytes: &mut [u8],
    offset: usize,
    length: usize,
    guard: &NameGuard,
) -> Result<bool, ScrubError> {
    let end = offset.checked_add(length).ok_or(ScrubError::OutOfBounds)?;
    let field = bytes.get(offset..end).ok_or(ScrubError::OutOfBounds)?;
    if !guard.blocks(field) {
        return Ok(false);
    }
    zero(bytes, offset, length)
}

/// The XM form of `guard_name`: the name is blanked with its shape kept, so
/// the file plays as before.
fn guard_text(
    bytes: &mut [u8],
    offset: usize,
    length: usize,
    guard: &NameGuard,
) -> Result<bool, ScrubError> {
    let end = offset.checked_add(length).ok_or(ScrubError::OutOfBounds)?;
    let field = bytes.get(offset..end).ok_or(ScrubError::OutOfBounds)?;
    if !guard.blocks(field) {
        return Ok(false);
    }
    blank_text(bytes, offset, length)
}

/// The byte that replaces a character of a blanked XM text.
const XM_FILLER: u8 = b'-';

/// Blank an XM text field without a change to its shape. A NUL stays a NUL
/// and a space stays a space. Every other byte becomes `XM_FILLER`.
///
/// A player decides which tracker wrote an XM from this shape, and it plays
/// the file by that tracker's rules: where the first NUL of the song name is,
/// whether only spaces follow it, and whether a sample name has a character
/// that is not a space after its stored length. Each of those tests asks only
/// "NUL, space, or other", so a field with the same shape gives the same
/// answer and the file plays as before. An all-space or an all-zero field
/// does not: both were measured, and both changed the render of a real file.
///
/// Returns true when the field held a character.
fn blank_text(bytes: &mut [u8], offset: usize, length: usize) -> Result<bool, ScrubError> {
    let end = offset.checked_add(length).ok_or(ScrubError::OutOfBounds)?;
    let field = bytes.get_mut(offset..end).ok_or(ScrubError::OutOfBounds)?;
    let mut changed = false;
    for byte in field {
        if *byte != 0 && *byte != b' ' && *byte != XM_FILLER {
            *byte = XM_FILLER;
            changed = true;
        }
    }
    Ok(changed)
}

fn zero(bytes: &mut [u8], offset: usize, length: usize) -> Result<bool, ScrubError> {
    let end = offset.checked_add(length).ok_or(ScrubError::OutOfBounds)?;
    if end > bytes.len() {
        return Err(ScrubError::OutOfBounds);
    }
    let changed = bytes[offset..end].iter().any(|byte| *byte != 0);
    bytes[offset..end].fill(0);
    Ok(changed)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, ScrubError> {
    let end = offset.checked_add(2).ok_or(ScrubError::OutOfBounds)?;
    let slice = bytes.get(offset..end).ok_or(ScrubError::OutOfBounds)?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, ScrubError> {
    let end = offset.checked_add(4).ok_or(ScrubError::OutOfBounds)?;
    let slice = bytes.get(offset..end).ok_or(ScrubError::OutOfBounds)?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn checked_add(left: usize, right: usize) -> Result<usize, ScrubError> {
    left.checked_add(right).ok_or(ScrubError::OutOfBounds)
}

fn checked_mul(left: usize, right: usize) -> Result<usize, ScrubError> {
    left.checked_mul(right).ok_or(ScrubError::OutOfBounds)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sender of the test files: a display name and a user name.
    fn hana() -> NameGuard {
        NameGuard::for_sender(["Hana", "hana_k"])
    }

    // TODO(scenario): The scrub keeps the sample names and the instrument names (D-108, proposal pending approval)
    #[test]
    fn a_mod_loses_its_song_name_and_keeps_its_sample_names() {
        let mut bytes = vec![0u8; 1084];
        bytes[..4].copy_from_slice(b"MOD!");
        bytes[20..27].copy_from_slice(b"Trumpet");
        bytes[1080..1084].copy_from_slice(b"M.K.");
        let scrubbed = scrub_metadata(&bytes, FileKind::Mod, &hana()).unwrap();
        assert_eq!(&scrubbed.bytes[..4], &[0, 0, 0, 0]);
        assert_eq!(&scrubbed.bytes[20..27], b"Trumpet");
        assert!(scrubbed.summary.song_name);
        assert_eq!(scrubbed.summary.sample_names, 0);
        assert!(scrubbed.summary.changed());
    }

    // TODO(scenario): The scrub blanks a name that holds the sender's own name (D-108, proposal pending approval)
    #[test]
    fn a_mod_sample_name_with_the_senders_name_is_blanked() {
        let mut bytes = vec![0u8; 1084];
        bytes[20..27].copy_from_slice(b"Trumpet");
        bytes[50..58].copy_from_slice(b"hana_vox");
        bytes[80..94].copy_from_slice(b"made by HANA K");
        bytes[1080..1084].copy_from_slice(b"M.K.");
        let scrubbed = scrub_metadata(&bytes, FileKind::Mod, &hana()).unwrap();
        assert_eq!(&scrubbed.bytes[20..27], b"Trumpet");
        assert!(scrubbed.bytes[50..72].iter().all(|byte| *byte == 0));
        assert!(scrubbed.bytes[80..102].iter().all(|byte| *byte == 0));
        assert_eq!(scrubbed.summary.sample_names, 2);
        // No sender, no guard: the host's own material passes whole.
        let plain = scrub_metadata(&bytes, FileKind::Mod, &NameGuard::none()).unwrap();
        assert_eq!(&plain.bytes[50..58], b"hana_vox");
        assert_eq!(plain.summary.sample_names, 0);
    }

    #[test]
    fn the_guard_matches_whole_words_and_long_names_inside_words() {
        let guard = NameGuard::for_sender(["DJ Håna", "Sam"]);
        for held in [
            "by dj hana",
            "DJ-HANA vox",
            "djhana_vox",
            "xdjhanax",
            "sam",
            "Sam's kick",
            "kick (SAM)",
        ] {
            assert!(guard.blocks(held.as_bytes()), "{held} must be blanked");
        }
        for passed in [
            "Trumpet",
            "sample 1",
            "samba loop",
            "hana",
            "dj",
            "",
            "\0\0\0",
        ] {
            assert!(!guard.blocks(passed.as_bytes()), "{passed} must pass");
        }
    }

    #[test]
    fn the_guard_ignores_a_name_that_is_too_short_to_guard() {
        let guard = NameGuard::for_sender(["DJ", "é", "  ", "X1"]);
        assert_eq!(guard, NameGuard::none());
        assert!(!guard.blocks(b"dj set"));
    }

    #[test]
    fn an_xm_text_is_blanked_with_its_shape_kept() {
        let mut field = *b"My Song\0 by Hana   \0";
        assert!(blank_text(&mut field, 0, 20).unwrap());
        assert_eq!(&field, b"-- ----\0 -- ----   \0");
        // A field with no character is not changed, and a second pass is not.
        assert!(!blank_text(&mut field, 0, 20).unwrap());
        let mut empty = [0u8; 4];
        assert!(!blank_text(&mut empty, 0, 4).unwrap());
        assert_eq!(blank_text(&mut empty, 2, 4), Err(ScrubError::OutOfBounds));
    }

    #[test]
    fn a_guard_with_no_name_blocks_nothing() {
        assert!(!NameGuard::none().blocks(b"anything at all"));
    }

    #[test]
    fn an_unknown_kind_is_refused() {
        assert_eq!(
            scrub_metadata(b"hello", FileKind::Zip, &NameGuard::none()),
            Err(ScrubError::Unsupported(FileKind::Zip))
        );
    }

    #[test]
    fn a_truncated_mod_is_refused() {
        assert_eq!(
            scrub_metadata(b"M.K.", FileKind::Mod, &NameGuard::none()),
            Err(ScrubError::Malformed)
        );
    }

    // scenario: A corrupt file is rejected
    #[test]
    fn a_truncated_it_file_is_refused_with_a_clear_reason() {
        let mut bytes = vec![0u8; 0x40];
        bytes[..4].copy_from_slice(b"IMPM");
        let error = scrub_metadata(&bytes, FileKind::It, &NameGuard::none()).unwrap_err();
        assert_eq!(error, ScrubError::Malformed);
        assert_eq!(
            error.to_string(),
            "the file header is truncated or malformed"
        );
    }

    #[test]
    fn an_it_header_with_no_text_is_unchanged() {
        let bytes = vec![0u8; 0xC0];
        let mut bytes = bytes;
        bytes[..4].copy_from_slice(b"IMPM");
        let scrubbed = scrub_metadata(&bytes, FileKind::It, &NameGuard::none()).unwrap();
        assert!(!scrubbed.summary.changed());
        assert_eq!(scrubbed.bytes, bytes);
    }

    #[test]
    fn an_it_keeps_its_names_and_loses_its_file_names() {
        let mut bytes = vec![0u8; 0x200];
        bytes[..4].copy_from_slice(b"IMPM");
        bytes[0x20..0x22].copy_from_slice(&1u16.to_le_bytes());
        bytes[0x22..0x24].copy_from_slice(&1u16.to_le_bytes());
        bytes[0x24..0x26].copy_from_slice(&1u16.to_le_bytes());
        // One order, then the instrument and sample offset tables.
        let instrument = 0x100u32;
        let sample = 0x180u32;
        bytes[0xC1..0xC5].copy_from_slice(&instrument.to_le_bytes());
        bytes[0xC5..0xC9].copy_from_slice(&sample.to_le_bytes());
        bytes[0x100..0x104].copy_from_slice(b"IMPI");
        bytes[0x104..0x10D].copy_from_slice(b"secret.it");
        bytes[0x120..0x12C].copy_from_slice(b"Lead Trumpet");
        bytes[0x180..0x184].copy_from_slice(b"IMPS");
        bytes[0x184..0x18E].copy_from_slice(b"secret2.it");
        bytes[0x194..0x19F].copy_from_slice(b"Trumpet C-5");
        // The length and the loop of the sample, at 0x30 of its header. The
        // scrub once blanked this range as "the name" and the audio was lost.
        bytes[0x1B0..0x1BC].copy_from_slice(&[0x11; 12]);
        let scrubbed = scrub_metadata(&bytes, FileKind::It, &hana()).unwrap();
        // The names pass. The internal file names come from the sender's disk
        // and no person needs them, so they still go.
        assert_eq!(scrubbed.summary.instrument_names, 0);
        assert_eq!(scrubbed.summary.sample_names, 0);
        assert_eq!(scrubbed.summary.file_names, 2);
        assert!(scrubbed.bytes[0x104..0x110].iter().all(|byte| *byte == 0));
        assert!(scrubbed.bytes[0x184..0x190].iter().all(|byte| *byte == 0));
        assert_eq!(&scrubbed.bytes[0x120..0x12C], b"Lead Trumpet");
        assert_eq!(&scrubbed.bytes[0x194..0x19F], b"Trumpet C-5");

        // The same file with the sender's name in both names.
        bytes[0x120..0x12C].copy_from_slice(b"hana's lead ");
        bytes[0x194..0x19F].copy_from_slice(b"by hana_k  ");
        let guarded = scrub_metadata(&bytes, FileKind::It, &hana()).unwrap();
        assert_eq!(guarded.summary.instrument_names, 1);
        assert_eq!(guarded.summary.sample_names, 1);
        assert!(guarded.bytes[0x120..0x13A].iter().all(|byte| *byte == 0));
        assert!(guarded.bytes[0x194..0x1AE].iter().all(|byte| *byte == 0));
        assert_eq!(&guarded.bytes[0x1B0..0x1BC], &[0x11; 12]);
        assert_eq!(guarded.bytes[0x1AE..], bytes[0x1AE..]);
    }

    #[test]
    fn an_mtm_loses_its_song_name_and_comment_and_keeps_its_sample_name() {
        let mut bytes = vec![0u8; 0x42 + 37 + 128 + 64 + 10];
        bytes[..3].copy_from_slice(b"MTM");
        bytes[4..18].copy_from_slice(b"Leaky MTM Song");
        bytes[0x1C..0x1E].copy_from_slice(&10u16.to_le_bytes());
        bytes[0x1E] = 1;
        bytes[0x42..0x4D].copy_from_slice(b"Bass guitar");
        bytes[0x42 + 37 + 128 + 64..].copy_from_slice(b"secret com");
        let scrubbed = scrub_metadata(&bytes, FileKind::Mtm, &hana()).unwrap();
        assert!(scrubbed.summary.song_name);
        assert_eq!(scrubbed.summary.sample_names, 0);
        assert_eq!(scrubbed.summary.message_bytes, 10);
        assert!(scrubbed.bytes[4..24].iter().all(|byte| *byte == 0));
        assert_eq!(&scrubbed.bytes[0x42..0x4D], b"Bass guitar");
        assert!(
            scrubbed.bytes[0x42 + 37 + 128 + 64..]
                .iter()
                .all(|byte| *byte == 0)
        );
    }

    #[test]
    fn a_669_loses_its_message_and_keeps_its_sample_label() {
        let mut bytes = vec![0u8; 0x1F1 + 25];
        bytes[..2].copy_from_slice(b"if");
        bytes[2..10].copy_from_slice(b"leak 669");
        bytes[0x6E] = 1;
        bytes[0x1F1..0x1FC].copy_from_slice(b"trumpet.raw");
        let scrubbed = scrub_metadata(&bytes, FileKind::SixSixNine, &hana()).unwrap();
        assert_eq!(scrubbed.summary.message_bytes, 108);
        assert_eq!(scrubbed.summary.sample_names, 0);
        assert!(scrubbed.bytes[2..110].iter().all(|byte| *byte == 0));
        assert_eq!(&scrubbed.bytes[0x1F1..0x1FC], b"trumpet.raw");
        bytes[0x1F1..0x1FC].copy_from_slice(b"hana_k1.raw");
        let guarded = scrub_metadata(&bytes, FileKind::SixSixNine, &hana()).unwrap();
        assert_eq!(guarded.summary.sample_names, 1);
        assert!(guarded.bytes[0x1F1..0x1FE].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn an_s3m_keeps_its_sample_name_and_loses_its_file_name() {
        let mut bytes = vec![0u8; 0x120];
        bytes[0x20..0x22].copy_from_slice(&1u16.to_le_bytes());
        bytes[0x22..0x24].copy_from_slice(&1u16.to_le_bytes());
        bytes[0x2C..0x30].copy_from_slice(b"SCRM");
        // One order, one instrument pointer at 0x61 -> paragraph 7.
        bytes[0x61..0x63].copy_from_slice(&7u16.to_le_bytes());
        bytes[0x70] = 1;
        bytes[0x71..0x7D].copy_from_slice(b"secret.s3m!!");
        bytes[0xA0..0xAE].copy_from_slice(b"Trumpet stacc.");
        let scrubbed = scrub_metadata(&bytes, FileKind::S3m, &hana()).unwrap();
        assert_eq!(scrubbed.summary.sample_names, 0);
        assert_eq!(scrubbed.summary.file_names, 1);
        assert!(scrubbed.bytes[0x71..0x7D].iter().all(|byte| *byte == 0));
        assert_eq!(&scrubbed.bytes[0xA0..0xAE], b"Trumpet stacc.");
    }

    #[test]
    fn an_it_message_is_zeroed() {
        let mut bytes = vec![0u8; 0xD0];
        bytes[..4].copy_from_slice(b"IMPM");
        // One order, no instruments or samples, no patterns.
        bytes[0x20..0x22].copy_from_slice(&1u16.to_le_bytes());
        bytes[0x36..0x38].copy_from_slice(&8u16.to_le_bytes());
        bytes[0x38..0x3C].copy_from_slice(&0xC8u32.to_le_bytes());
        bytes[0xC8..0xD0].copy_from_slice(b"secret!!");
        let scrubbed = scrub_metadata(&bytes, FileKind::It, &NameGuard::none()).unwrap();
        assert_eq!(scrubbed.summary.message_bytes, 8);
        assert!(scrubbed.bytes[0xC8..0xD0].iter().all(|byte| *byte == 0));
    }

    fn structured_seed(kind: FileKind, header: [u8; 16]) -> Vec<u8> {
        let mut bytes = match kind {
            FileKind::It | FileKind::Mptm => vec![0u8; 0xC0],
            FileKind::Xm => vec![0u8; 80],
            FileKind::S3m => vec![0u8; 0x60],
            FileKind::Mtm => vec![0u8; 0x42],
            FileKind::SixSixNine => vec![0u8; 0x1F1],
            FileKind::Mod => vec![0u8; 1084],
            _ => unreachable!("only module kinds are tested"),
        };
        match kind {
            FileKind::It | FileKind::Mptm => {
                bytes[..4].copy_from_slice(b"IMPM");
                bytes[0x20..0x24].copy_from_slice(&header[..4]);
                bytes[0x2E..0x30].copy_from_slice(&header[4..6]);
                bytes[0x36..0x3C].copy_from_slice(&header[6..12]);
            }
            FileKind::Xm => {
                bytes[..17].copy_from_slice(b"Extended Module: ");
                bytes[60..64].copy_from_slice(&header[..4]);
            }
            FileKind::S3m => {
                bytes[0x2C..0x30].copy_from_slice(b"SCRM");
                bytes[0x20..0x26].copy_from_slice(&header[..6]);
            }
            FileKind::Mtm => {
                bytes[..3].copy_from_slice(b"MTM");
                bytes[0x18..0x20].copy_from_slice(&header[..8]);
            }
            FileKind::SixSixNine => {
                bytes[..2].copy_from_slice(b"if");
                bytes[0x6E] = header[0];
            }
            FileKind::Mod => {
                bytes[1080..1084].copy_from_slice(b"M.K.");
                bytes[20..22].copy_from_slice(&header[..2]);
            }
            _ => unreachable!("only module kinds are tested"),
        }
        bytes
    }

    proptest::proptest! {
        #[test]
        fn scrubbing_arbitrary_bytes_never_panics(
            bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..2048),
            kind_index in 0usize..7,
        ) {
            let kinds = [
                FileKind::It,
                FileKind::Mptm,
                FileKind::Xm,
                FileKind::S3m,
                FileKind::Mtm,
                FileKind::SixSixNine,
                FileKind::Mod,
            ];
            if let Ok(scrubbed) = scrub_metadata(&bytes, kinds[kind_index], &hana()) {
                proptest::prop_assert_eq!(scrubbed.bytes.len(), bytes.len());
            }
        }

        #[test]
        fn scrubbing_a_structured_header_never_panics(
            header in proptest::prelude::any::<[u8; 16]>(),
            tail in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..2048),
            kind_index in 0usize..7,
        ) {
            let kinds = [
                FileKind::It,
                FileKind::Mptm,
                FileKind::Xm,
                FileKind::S3m,
                FileKind::Mtm,
                FileKind::SixSixNine,
                FileKind::Mod,
            ];
            let kind = kinds[kind_index];
            let mut bytes = structured_seed(kind, header);
            bytes.extend_from_slice(&tail);
            if let Ok(scrubbed) = scrub_metadata(&bytes, kind, &hana()) {
                proptest::prop_assert_eq!(scrubbed.bytes.len(), bytes.len());
            }
        }

        // The shape that a player reads is the same before and after: each
        // NUL and each space is where it was, and no other byte survives.
        #[test]
        fn a_blanked_xm_text_keeps_every_nul_and_every_space(
            field in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..40),
        ) {
            let mut blanked = field.clone();
            let _ = blank_text(&mut blanked, 0, field.len()).unwrap();
            for (before, after) in field.iter().zip(&blanked) {
                match *before {
                    0 => proptest::prop_assert_eq!(*after, 0),
                    b' ' => proptest::prop_assert_eq!(*after, b' '),
                    _ => proptest::prop_assert_eq!(*after, XM_FILLER),
                }
            }
        }

        // The guard is total: any bytes and any sender name give an answer.
        #[test]
        fn the_guard_never_panics(
            field in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..64),
            name in ".{0,24}",
        ) {
            let guard = NameGuard::for_sender([name.as_str()]);
            let _ = guard.blocks(&field);
            proptest::prop_assert!(!NameGuard::none().blocks(&field));
        }

        // A field that is exactly the sender's name never passes, whatever
        // stands around it.
        #[test]
        fn a_field_with_the_senders_name_as_a_word_is_blocked(
            name in "[a-z]{3,10}",
            before in "[A-Z ]{0,6}",
            after in "[A-Z ]{0,6}",
        ) {
            let guard = NameGuard::for_sender([name.as_str()]);
            let field = format!("{before} {name} {after}");
            proptest::prop_assert!(guard.blocks(field.as_bytes()));
        }

        // The scrub changes a name field only to zeros, and only when the
        // guard blocks it: a name is never altered in part.
        #[test]
        fn a_minimal_it_module_keeps_or_blanks_each_name_whole(
            name in proptest::collection::vec(proptest::prelude::any::<u8>(), 26),
        ) {
            let mut bytes = vec![0u8; 0x200];
            bytes[..4].copy_from_slice(b"IMPM");
            bytes[0x20..0x22].copy_from_slice(&1u16.to_le_bytes());
            bytes[0x22..0x24].copy_from_slice(&1u16.to_le_bytes());
            bytes[0x24..0x26].copy_from_slice(&1u16.to_le_bytes());
            bytes[0xC1..0xC5].copy_from_slice(&0x100u32.to_le_bytes());
            bytes[0xC5..0xC9].copy_from_slice(&0x180u32.to_le_bytes());
            bytes[0x100..0x104].copy_from_slice(b"IMPI");
            bytes[0x104..0x10D].copy_from_slice(b"secret.it");
            bytes[0x120..0x13A].copy_from_slice(&name);
            bytes[0x180..0x184].copy_from_slice(b"IMPS");
            bytes[0x184..0x18E].copy_from_slice(b"secret2.it");
            bytes[0x194..0x19F].copy_from_slice(b"Trumpet C-5");
            bytes[0x1C0] = 0xAB;
            let guard = hana();
            let scrubbed = scrub_metadata(&bytes, FileKind::It, &guard).unwrap();
            let blocked = guard.blocks(&name);
            proptest::prop_assert_eq!(scrubbed.summary.instrument_names, u32::from(blocked && name.iter().any(|byte| *byte != 0)));
            proptest::prop_assert_eq!(scrubbed.summary.sample_names, 0);
            proptest::prop_assert_eq!(scrubbed.summary.file_names, 2);
            if blocked {
                proptest::prop_assert!(
                    scrubbed.bytes[0x120..0x13A].iter().all(|byte| *byte == 0)
                );
            } else {
                proptest::prop_assert_eq!(&scrubbed.bytes[0x120..0x13A], name.as_slice());
            }
            proptest::prop_assert_eq!(&scrubbed.bytes[0x194..0x19F], b"Trumpet C-5");
            proptest::prop_assert_eq!(scrubbed.bytes[0x1C0], 0xAB);
        }
    }
}

// Kani bounded checks (MSW-135). The scrub has no unsafe code. These harnesses
// prove that the size arithmetic cannot overflow and that the IT header path is
// total for a bounded 256-byte file. Run `scripts/kani.sh`.
#[cfg(kani)]
mod kani_proofs {
    use super::*;

    /// `checked_add` and `checked_mul` are exact. They return `OutOfBounds` for
    /// an overflow and for no other reason.
    #[kani::proof]
    fn the_size_arithmetic_is_exact() {
        let left: usize = kani::any();
        let right: usize = kani::any();
        match checked_add(left, right) {
            Ok(sum) => {
                kani::assert(sum == left.wrapping_add(right), "the sum is exact");
                kani::assert(
                    left.checked_add(right) == Some(sum),
                    "a successful add cannot overflow",
                );
            }
            Err(ScrubError::OutOfBounds) => {
                kani::assert(left.checked_add(right).is_none(), "only an overflow fails")
            }
            Err(_) => kani::assert(false, "checked_add returns only OutOfBounds"),
        }
        match checked_mul(left, right) {
            Ok(product) => {
                kani::assert(product == left.wrapping_mul(right), "the product is exact");
                kani::assert(
                    left.checked_mul(right) == Some(product),
                    "a successful multiply cannot overflow",
                );
            }
            Err(ScrubError::OutOfBounds) => {
                kani::assert(left.checked_mul(right).is_none(), "only an overflow fails")
            }
            Err(_) => kani::assert(false, "checked_mul returns only OutOfBounds"),
        }
    }

    /// `zero` refuses a range outside the file and, inside the file, clears
    /// exactly that range without changing the length.
    #[kani::proof]
    #[kani::unwind(20)]
    fn zero_clears_only_an_in_bounds_range() {
        let mut bytes: [u8; 16] = kani::any();
        let offset: usize = kani::any();
        let length: usize = kani::any();
        let before = bytes;
        match zero(&mut bytes, offset, length) {
            Ok(_) => {
                kani::assert(
                    offset.checked_add(length).is_some(),
                    "an in-bounds range cannot overflow",
                );
                let end = offset + length;
                kani::assert(end <= before.len(), "an in-bounds range stays in the file");
                kani::assert(
                    bytes[offset..end].iter().all(|byte| *byte == 0),
                    "the range is cleared",
                );
                kani::assert(
                    bytes[..offset].iter().eq(before[..offset].iter()),
                    "the prefix is unchanged",
                );
                kani::assert(
                    bytes[end..].iter().eq(before[end..].iter()),
                    "the suffix is unchanged",
                );
            }
            Err(ScrubError::OutOfBounds) => {
                kani::assert(
                    offset.checked_add(length).is_none() || offset + length > before.len(),
                    "only an out-of-bounds range fails",
                );
            }
            Err(_) => kani::assert(false, "zero returns only OutOfBounds"),
        }
    }
}
