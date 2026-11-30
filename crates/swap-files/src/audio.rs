//! Audio metadata scrub (MSW-182).
//!
//! WAV, FLAC, and MP3 carry author and title text in tag containers around the
//! audio. The scrub rebuilds the container with the audio payload only and
//! keeps the payload bytes identical. A layout that does not parse is refused,
//! not guessed. Ogg needs page re-segmentation; the app refuses it instead.

use crate::policy::FileKind;
use crate::scrub::ScrubError;

/// Scrubbed audio bytes and the names of the containers that the scrub
/// removed. The names are for the host only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AudioScrub {
    pub bytes: Vec<u8>,
    pub removed: Vec<String>,
}

pub(crate) fn scrub_audio(bytes: &[u8], kind: FileKind) -> Result<AudioScrub, ScrubError> {
    match kind {
        FileKind::Wav => scrub_wav(bytes),
        FileKind::Flac => scrub_flac(bytes),
        FileKind::Mp3 => scrub_mp3(bytes),
        other => Err(ScrubError::Unsupported(other)),
    }
}

/// The audio payload: the WAV `data` chunk, the FLAC frames, or the MP3 frames.
/// The prepare step compares the payload before and after the scrub.
pub fn audio_payload(bytes: &[u8], kind: FileKind) -> Result<&[u8], ScrubError> {
    match kind {
        FileKind::Wav => Ok(wav_layout(bytes)?.data),
        FileKind::Flac => Ok(flac_layout(bytes)?.frames),
        FileKind::Mp3 => Ok(mp3_layout(bytes)?.frames),
        other => Err(ScrubError::Unsupported(other)),
    }
}

// ---------------------------------------------------------------- WAV

struct WavLayout<'a> {
    fmt: &'a [u8],
    fact: Option<&'a [u8]>,
    data: &'a [u8],
    removed: Vec<String>,
}

/// Walk the RIFF chunks inside the declared form. Keep `fmt `, `fact`, and
/// `data`; name every other chunk and any bytes after the form as removed.
fn wav_layout(bytes: &[u8]) -> Result<WavLayout<'_>, ScrubError> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(ScrubError::Malformed);
    }
    let declared = read_u32_le(bytes, 4)? as usize;
    let end = declared.saturating_add(8).min(bytes.len());
    if end < 12 {
        return Err(ScrubError::Malformed);
    }
    let mut fmt = None;
    let mut fact = None;
    let mut data = None;
    let mut removed = Vec::new();
    let mut cursor = 12usize;
    while end - cursor >= 8 {
        let id = &bytes[cursor..cursor + 4];
        let size = read_u32_le(bytes, cursor + 4)? as usize;
        let start = cursor + 8;
        let body_end = start.checked_add(size).ok_or(ScrubError::OutOfBounds)?;
        if body_end > end {
            return Err(ScrubError::OutOfBounds);
        }
        let body = &bytes[start..body_end];
        if id == b"data" && fmt.is_none() {
            return Err(ScrubError::Malformed);
        }
        let slot = match id {
            b"fmt " => Some(&mut fmt),
            b"fact" => Some(&mut fact),
            b"data" => Some(&mut data),
            _ => None,
        };
        match slot {
            Some(slot) if slot.is_some() => return Err(ScrubError::Malformed),
            Some(slot) => *slot = Some(body),
            None => removed.push(chunk_name(id)),
        }
        // A missing pad byte after the last chunk is common; tolerate it.
        cursor = body_end.saturating_add(size % 2).min(end);
    }
    if cursor < bytes.len() {
        removed.push("trailing bytes".to_string());
    }
    Ok(WavLayout {
        fmt: fmt.ok_or(ScrubError::Malformed)?,
        fact,
        data: data.ok_or(ScrubError::Malformed)?,
        removed,
    })
}

fn scrub_wav(bytes: &[u8]) -> Result<AudioScrub, ScrubError> {
    let layout = wav_layout(bytes)?;
    let mut body = b"WAVE".to_vec();
    push_riff_chunk(&mut body, b"fmt ", layout.fmt)?;
    if let Some(fact) = layout.fact {
        push_riff_chunk(&mut body, b"fact", fact)?;
    }
    push_riff_chunk(&mut body, b"data", layout.data)?;
    let size = u32::try_from(body.len()).map_err(|_| ScrubError::OutOfBounds)?;
    let mut output = Vec::with_capacity(body.len() + 8);
    output.extend_from_slice(b"RIFF");
    output.extend_from_slice(&size.to_le_bytes());
    output.extend_from_slice(&body);
    Ok(AudioScrub {
        bytes: output,
        removed: layout.removed,
    })
}

fn push_riff_chunk(output: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) -> Result<(), ScrubError> {
    let size = u32::try_from(body.len()).map_err(|_| ScrubError::OutOfBounds)?;
    output.extend_from_slice(id);
    output.extend_from_slice(&size.to_le_bytes());
    output.extend_from_slice(body);
    if body.len() % 2 == 1 {
        output.push(0);
    }
    Ok(())
}

fn chunk_name(id: &[u8]) -> String {
    id.iter()
        .map(|byte| {
            if byte.is_ascii_graphic() || *byte == b' ' {
                char::from(*byte)
            } else {
                '?'
            }
        })
        .collect()
}

// ---------------------------------------------------------------- FLAC

const FLAC_STREAMINFO: u8 = 0;
const FLAC_SEEKTABLE: u8 = 3;

struct FlacLayout<'a> {
    kept: Vec<(u8, &'a [u8])>,
    frames: &'a [u8],
    removed: Vec<String>,
}

/// Walk the FLAC metadata blocks. Keep STREAMINFO and SEEKTABLE; name every
/// other block and any trailing tag as removed. The frames follow the last
/// block and must start with a frame sync code.
fn flac_layout(bytes: &[u8]) -> Result<FlacLayout<'_>, ScrubError> {
    if bytes.len() < 4 || &bytes[..4] != b"fLaC" {
        return Err(ScrubError::Malformed);
    }
    let mut kept = Vec::new();
    let mut removed = Vec::new();
    let mut cursor = 4usize;
    loop {
        if bytes.len() - cursor < 4 {
            return Err(ScrubError::OutOfBounds);
        }
        let header = bytes[cursor];
        let kind = header & 0x7F;
        let size = usize::from(bytes[cursor + 1]) << 16
            | usize::from(bytes[cursor + 2]) << 8
            | usize::from(bytes[cursor + 3]);
        let start = cursor + 4;
        let end = start.checked_add(size).ok_or(ScrubError::OutOfBounds)?;
        if end > bytes.len() {
            return Err(ScrubError::OutOfBounds);
        }
        let first = cursor == 4;
        if first != (kind == FLAC_STREAMINFO) || kind == 127 {
            return Err(ScrubError::Malformed);
        }
        if kind == FLAC_STREAMINFO && size != 34 {
            return Err(ScrubError::Malformed);
        }
        match kind {
            FLAC_STREAMINFO | FLAC_SEEKTABLE => kept.push((kind, &bytes[start..end])),
            1 => removed.push("PADDING".to_string()),
            2 => removed.push("APPLICATION".to_string()),
            4 => removed.push("VORBIS_COMMENT".to_string()),
            5 => removed.push("CUESHEET".to_string()),
            6 => removed.push("PICTURE".to_string()),
            other => removed.push(format!("block {other}")),
        }
        cursor = end;
        if header & 0x80 != 0 {
            break;
        }
    }
    let end = strip_trailing_tags(bytes, cursor, &mut removed)?;
    let frames = &bytes[cursor..end];
    if !frames.is_empty() && (frames.len() < 2 || frames[0] != 0xFF || frames[1] & 0xFE != 0xF8) {
        return Err(ScrubError::Malformed);
    }
    Ok(FlacLayout {
        kept,
        frames,
        removed,
    })
}

fn scrub_flac(bytes: &[u8]) -> Result<AudioScrub, ScrubError> {
    let layout = flac_layout(bytes)?;
    let mut output = b"fLaC".to_vec();
    let last = layout.kept.len() - 1;
    for (index, (kind, body)) in layout.kept.iter().enumerate() {
        let flag = if index == last { 0x80 } else { 0 };
        let size = body.len().to_be_bytes();
        output.push(kind | flag);
        output.extend_from_slice(&size[size.len() - 3..]);
        output.extend_from_slice(body);
    }
    output.extend_from_slice(layout.frames);
    Ok(AudioScrub {
        bytes: output,
        removed: layout.removed,
    })
}

// ---------------------------------------------------------------- MP3

struct Mp3Layout<'a> {
    frames: &'a [u8],
    removed: Vec<String>,
}

/// Strip leading ID3v2 tags and trailing ID3v1, APE, Lyrics3, and appended
/// ID3v2 tags. The rest must be a chain of MPEG audio frames. Zero padding is
/// kept; any other byte outside a frame refuses the file, because it can hold
/// text that the scrub cannot name.
fn mp3_layout(bytes: &[u8]) -> Result<Mp3Layout<'_>, ScrubError> {
    let mut removed = Vec::new();
    let mut start = 0usize;
    while bytes[start..].starts_with(b"ID3") {
        let header = bytes
            .get(start..start + 10)
            .ok_or(ScrubError::OutOfBounds)?;
        let size = syncsafe(&header[6..10])?;
        let footer = if header[5] & 0x10 != 0 { 10 } else { 0 };
        start = start
            .checked_add(10 + footer)
            .and_then(|value| value.checked_add(size))
            .ok_or(ScrubError::OutOfBounds)?;
        if start > bytes.len() {
            return Err(ScrubError::OutOfBounds);
        }
        push_once(&mut removed, "ID3v2");
    }
    let end = strip_trailing_tags(bytes, start, &mut removed)?;
    let frames = &bytes[start..end];
    check_mpeg_frames(frames)?;
    Ok(Mp3Layout { frames, removed })
}

fn scrub_mp3(bytes: &[u8]) -> Result<AudioScrub, ScrubError> {
    let layout = mp3_layout(bytes)?;
    Ok(AudioScrub {
        bytes: layout.frames.to_vec(),
        removed: layout.removed,
    })
}

fn check_mpeg_frames(frames: &[u8]) -> Result<(), ScrubError> {
    let mut cursor = 0usize;
    let mut count = 0usize;
    while cursor < frames.len() {
        if frames[cursor] == 0 {
            cursor += 1;
            continue;
        }
        let rest = &frames[cursor..];
        let length = match rest.get(..4) {
            Some(header) => mpeg_frame_length([header[0], header[1], header[2], header[3]]),
            None => None,
        };
        match length {
            Some(length) if length <= rest.len() => {
                cursor += length;
                count += 1;
            }
            // A short last frame is common after a cut; keep it.
            Some(_) if count > 0 => return Ok(()),
            None if count > 0 && rest.len() < 4 && rest[0] == 0xFF => return Ok(()),
            _ => return Err(ScrubError::Malformed),
        }
    }
    if count == 0 {
        return Err(ScrubError::Malformed);
    }
    Ok(())
}

/// The byte length of an MPEG-1/2/2.5 Layer I/II/III frame from its 4-byte
/// header, or `None` for an invalid or free-format header.
fn mpeg_frame_length(header: [u8; 4]) -> Option<usize> {
    const BITRATES: [[u16; 15]; 5] = [
        [
            0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
        ],
        [
            0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
        ],
        [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ],
        [
            0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
        ],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    ];
    const RATES: [[u32; 3]; 3] = [
        [44_100, 48_000, 32_000],
        [22_050, 24_000, 16_000],
        [11_025, 12_000, 8_000],
    ];
    if header[0] != 0xFF || header[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = (header[1] >> 3) & 3; // 0: 2.5, 1: reserved, 2: 2, 3: 1
    let layer = (header[1] >> 1) & 3; // 1: III, 2: II, 3: I
    let bitrate_index = usize::from(header[2] >> 4);
    let rate_index = usize::from((header[2] >> 2) & 3);
    let padding = u32::from((header[2] >> 1) & 1);
    if version == 1 || layer == 0 || bitrate_index == 0 || bitrate_index == 15 || rate_index == 3 {
        return None;
    }
    let mpeg1 = version == 3;
    let table = match (mpeg1, layer) {
        (true, 3) => 0,
        (true, 2) => 1,
        (true, _) => 2,
        (false, 3) => 3,
        (false, _) => 4,
    };
    let bitrate = u32::from(BITRATES[table][bitrate_index]) * 1000;
    let rate = RATES[match version {
        3 => 0,
        2 => 1,
        _ => 2,
    }][rate_index];
    let length = match layer {
        3 => (12 * bitrate / rate + padding) * 4,
        1 if !mpeg1 => 72 * bitrate / rate + padding,
        _ => 144 * bitrate / rate + padding,
    };
    usize::try_from(length).ok()
}

// ---------------------------------------------------------------- shared

/// Strip trailing tags back to `floor`: ID3v1 (and the enhanced TAG+ block),
/// APEv1/v2, Lyrics3 v1/v2, and an appended ID3v2.4 tag with a footer.
fn strip_trailing_tags(
    bytes: &[u8],
    floor: usize,
    removed: &mut Vec<String>,
) -> Result<usize, ScrubError> {
    let mut end = bytes.len();
    loop {
        let tail = &bytes[floor..end];
        let length = tail.len();
        if length >= 128 && tail[length - 128..].starts_with(b"TAG") {
            end -= 128;
            if length >= 128 + 227 && tail[length - 128 - 227..].starts_with(b"TAG+") {
                end -= 227;
            }
            push_once(removed, "ID3v1");
        } else if length >= 32 && tail[length - 32..].starts_with(b"APETAGEX") {
            let footer = &tail[length - 32..];
            let size = read_u32_le(footer, 12)? as usize;
            let flags = read_u32_le(footer, 20)?;
            let header = if flags & 0x8000_0000 != 0 { 32 } else { 0 };
            if size < 32 {
                return Err(ScrubError::Malformed);
            }
            let total = size.checked_add(header).ok_or(ScrubError::OutOfBounds)?;
            if total > length {
                return Err(ScrubError::OutOfBounds);
            }
            end -= total;
            push_once(removed, "APE");
        } else if length >= 15 && tail.ends_with(b"LYRICS200") {
            let digits = &tail[length - 15..length - 9];
            if !digits.iter().all(u8::is_ascii_digit) {
                return Err(ScrubError::Malformed);
            }
            let size = digits.iter().fold(0usize, |value, digit| {
                value * 10 + usize::from(digit - b'0')
            });
            let total = size + 15;
            if total > length || !tail[length - total..].starts_with(b"LYRICSBEGIN") {
                return Err(ScrubError::Malformed);
            }
            end -= total;
            push_once(removed, "Lyrics3");
        } else if tail.ends_with(b"LYRICSEND") {
            // Lyrics3 v1 holds at most 5100 bytes of lyrics.
            let window = length.saturating_sub(5100 + 20);
            let begin = tail[window..]
                .windows(11)
                .rposition(|candidate| candidate == b"LYRICSBEGIN")
                .ok_or(ScrubError::Malformed)?;
            end = floor + window + begin;
            push_once(removed, "Lyrics3");
        } else if length >= 10 && tail[length - 10..].starts_with(b"3DI") {
            let size = syncsafe(&tail[length - 4..])?;
            let total = size.checked_add(20).ok_or(ScrubError::OutOfBounds)?;
            if total > length || !tail[length - total..].starts_with(b"ID3") {
                return Err(ScrubError::Malformed);
            }
            end -= total;
            push_once(removed, "ID3v2");
        } else {
            return Ok(end);
        }
    }
}

/// A 28-bit ID3v2 syncsafe integer. A byte with the high bit set is invalid.
fn syncsafe(bytes: &[u8]) -> Result<usize, ScrubError> {
    let bytes: &[u8; 4] = bytes.try_into().map_err(|_| ScrubError::OutOfBounds)?;
    if bytes.iter().any(|byte| byte & 0x80 != 0) {
        return Err(ScrubError::Malformed);
    }
    Ok(bytes
        .iter()
        .fold(0usize, |value, byte| (value << 7) | usize::from(*byte)))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, ScrubError> {
    let end = offset.checked_add(4).ok_or(ScrubError::OutOfBounds)?;
    let slice = bytes.get(offset..end).ok_or(ScrubError::OutOfBounds)?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn push_once(removed: &mut Vec<String>, name: &str) {
    if !removed.iter().any(|existing| existing == name) {
        removed.push(name.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRETS: [&[u8]; 3] = [b"Secret Artist", b"Secret Title", b"secret-file-name"];

    fn assert_no_secret(bytes: &[u8]) {
        for secret in SECRETS {
            assert!(
                !bytes.windows(secret.len()).any(|window| window == secret),
                "the output still has {:?}",
                String::from_utf8_lossy(secret)
            );
        }
    }

    fn riff_chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut chunk = id.to_vec();
        chunk.extend_from_slice(&(body.len() as u32).to_le_bytes());
        chunk.extend_from_slice(body);
        if body.len() % 2 == 1 {
            chunk.push(0);
        }
        chunk
    }

    fn riff(chunks: &[Vec<u8>]) -> Vec<u8> {
        let body: Vec<u8> = chunks.concat();
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&((body.len() + 4) as u32).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(&body);
        bytes
    }

    fn fmt_body() -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&1u16.to_le_bytes());
        body.extend_from_slice(&2u16.to_le_bytes());
        body.extend_from_slice(&44_100u32.to_le_bytes());
        body.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
        body.extend_from_slice(&4u16.to_le_bytes());
        body.extend_from_slice(&16u16.to_le_bytes());
        body
    }

    fn pcm(length: usize) -> Vec<u8> {
        (0..length).map(|index| (index * 31 % 251) as u8).collect()
    }

    pub(crate) fn tagged_wav() -> Vec<u8> {
        let mut info = b"INFO".to_vec();
        info.extend(riff_chunk(b"IART", b"Secret Artist\0"));
        info.extend(riff_chunk(b"INAM", b"Secret Title\0"));
        let mut bytes = riff(&[
            riff_chunk(b"bext", b"Secret Artist originator"),
            riff_chunk(b"fmt ", &fmt_body()),
            riff_chunk(b"LIST", &info),
            riff_chunk(b"data", &pcm(4_001)),
            riff_chunk(b"iXML", b"<PROJECT>secret-file-name</PROJECT>"),
            riff_chunk(b"id3 ", b"ID3\x04\0\0\0\0\0\x10TPE1Secret Artist"),
        ]);
        // An ID3v1 tag appended after the RIFF form.
        let mut id3v1 = b"TAG".to_vec();
        id3v1.extend_from_slice(b"Secret Title");
        id3v1.resize(128, 0);
        bytes.extend(id3v1);
        bytes
    }

    fn streaminfo() -> Vec<u8> {
        (0..34).map(|index| index as u8).collect()
    }

    fn flac_block(kind: u8, last: bool, body: &[u8]) -> Vec<u8> {
        let length = body.len() as u32;
        let mut block = vec![kind | if last { 0x80 } else { 0 }];
        block.extend_from_slice(&length.to_be_bytes()[1..]);
        block.extend_from_slice(body);
        block
    }

    fn flac_frames() -> Vec<u8> {
        let mut frames = vec![0xFF, 0xF8, 0x69, 0x08];
        frames.extend(pcm(3_000));
        frames
    }

    pub(crate) fn tagged_flac() -> Vec<u8> {
        let mut comment = Vec::new();
        comment.extend_from_slice(&6u32.to_le_bytes());
        comment.extend_from_slice(b"vendor");
        comment.extend_from_slice(&2u32.to_le_bytes());
        for field in [&b"ARTIST=Secret Artist"[..], b"TITLE=Secret Title"] {
            comment.extend_from_slice(&(field.len() as u32).to_le_bytes());
            comment.extend_from_slice(field);
        }
        let mut bytes = b"fLaC".to_vec();
        bytes.extend(flac_block(0, false, &streaminfo()));
        bytes.extend(flac_block(4, false, &comment));
        bytes.extend(flac_block(3, false, &[0x11; 18]));
        bytes.extend(flac_block(2, false, b"appIsecret-file-name"));
        bytes.extend(flac_block(5, false, b"Secret Title cue"));
        bytes.extend(flac_block(6, false, b"Secret Artist picture"));
        bytes.extend(flac_block(1, true, &[0; 64]));
        bytes.extend(flac_frames());
        bytes
    }

    /// An MPEG-1 Layer III frame, 128 kbit/s, 44.1 kHz, no padding: 417 bytes.
    fn mp3_frames(count: usize) -> Vec<u8> {
        let mut frames = Vec::new();
        for index in 0..count {
            frames.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
            frames.extend((0..413).map(|byte| ((byte + index * 7) % 256) as u8));
        }
        frames
    }

    fn syncsafe(value: u32) -> [u8; 4] {
        [
            ((value >> 21) & 0x7F) as u8,
            ((value >> 14) & 0x7F) as u8,
            ((value >> 7) & 0x7F) as u8,
            (value & 0x7F) as u8,
        ]
    }

    pub(crate) fn tagged_mp3() -> Vec<u8> {
        // ID3v2.4 with an extended header and a footer.
        let mut body = vec![0, 0, 0, 6, 1, 0];
        body.extend_from_slice(b"TPE1");
        body.extend_from_slice(&syncsafe(14));
        body.extend_from_slice(&[0, 0, 3]);
        body.extend_from_slice(b"Secret Artist");
        let mut bytes = b"ID3\x04\x00\x50".to_vec();
        bytes.extend_from_slice(&syncsafe(body.len() as u32));
        bytes.extend_from_slice(&body);
        bytes.extend_from_slice(b"3DI\x04\x00\x50");
        bytes.extend_from_slice(&syncsafe(body.len() as u32));
        // A second, plain ID3v2.3 tag.
        bytes.extend_from_slice(b"ID3\x03\x00\x00");
        bytes.extend_from_slice(&syncsafe(16));
        bytes.extend_from_slice(b"TIT2Secret Title");
        bytes.extend(mp3_frames(5));
        // APEv2 with a header.
        let items = b"Artist\0Secret Artist";
        let size = (items.len() + 32) as u32;
        let ape_part = |flags: u32| {
            let mut part = b"APETAGEX".to_vec();
            part.extend_from_slice(&2000u32.to_le_bytes());
            part.extend_from_slice(&size.to_le_bytes());
            part.extend_from_slice(&1u32.to_le_bytes());
            part.extend_from_slice(&flags.to_le_bytes());
            part.extend_from_slice(&[0; 8]);
            part
        };
        bytes.extend(ape_part(0xA000_0000));
        bytes.extend_from_slice(items);
        bytes.extend(ape_part(0x8000_0000));
        // Lyrics3v2.
        let lyrics = b"LYRICSBEGININD00002Secret Title";
        bytes.extend_from_slice(lyrics);
        bytes.extend_from_slice(format!("{:06}", lyrics.len()).as_bytes());
        bytes.extend_from_slice(b"LYRICS200");
        // ID3v1.
        let mut id3v1 = b"TAG".to_vec();
        id3v1.extend_from_slice(b"Secret Title");
        id3v1.resize(128, 0);
        bytes.extend(id3v1);
        bytes
    }

    #[test]
    fn a_wav_keeps_only_the_format_and_the_audio() {
        let original = tagged_wav();
        let scrubbed = scrub_audio(&original, FileKind::Wav).unwrap();
        assert_no_secret(&scrubbed.bytes);
        assert_eq!(
            scrubbed.bytes,
            riff(&[
                riff_chunk(b"fmt ", &fmt_body()),
                riff_chunk(b"data", &pcm(4_001))
            ])
        );
        assert_eq!(
            crate::render::wav_audio_data(&scrubbed.bytes).unwrap(),
            crate::render::wav_audio_data(&original).unwrap()
        );
        assert_eq!(
            audio_payload(&scrubbed.bytes, FileKind::Wav).unwrap(),
            &pcm(4_001)[..]
        );
        for name in ["bext", "LIST", "iXML", "id3 ", "trailing bytes"] {
            assert!(
                scrubbed.removed.iter().any(|removed| removed == name),
                "{name}"
            );
        }
    }

    #[test]
    fn a_wav_keeps_the_fact_chunk() {
        let original = riff(&[
            riff_chunk(b"fmt ", &fmt_body()),
            riff_chunk(b"fact", &[1, 0, 0, 0]),
            riff_chunk(b"data", &pcm(10)),
        ]);
        let scrubbed = scrub_audio(&original, FileKind::Wav).unwrap();
        assert_eq!(scrubbed.bytes, original);
        assert!(scrubbed.removed.is_empty());
    }

    #[test]
    fn a_wav_without_audio_or_with_two_data_chunks_is_refused() {
        let no_data = riff(&[riff_chunk(b"fmt ", &fmt_body())]);
        assert_eq!(
            scrub_audio(&no_data, FileKind::Wav),
            Err(ScrubError::Malformed)
        );
        let two = riff(&[
            riff_chunk(b"fmt ", &fmt_body()),
            riff_chunk(b"data", &pcm(4)),
            riff_chunk(b"data", &pcm(4)),
        ]);
        assert_eq!(scrub_audio(&two, FileKind::Wav), Err(ScrubError::Malformed));
        let mut truncated = riff(&[
            riff_chunk(b"fmt ", &fmt_body()),
            riff_chunk(b"data", &pcm(40)),
        ]);
        truncated.truncate(truncated.len() - 10);
        assert_eq!(
            scrub_audio(&truncated, FileKind::Wav),
            Err(ScrubError::OutOfBounds)
        );
    }

    #[test]
    fn a_flac_keeps_the_stream_info_the_seek_table_and_the_frames() {
        let original = tagged_flac();
        let scrubbed = scrub_audio(&original, FileKind::Flac).unwrap();
        assert_no_secret(&scrubbed.bytes);
        let mut expected = b"fLaC".to_vec();
        expected.extend(flac_block(0, false, &streaminfo()));
        expected.extend(flac_block(3, true, &[0x11; 18]));
        expected.extend(flac_frames());
        assert_eq!(scrubbed.bytes, expected);
        assert_eq!(
            audio_payload(&scrubbed.bytes, FileKind::Flac).unwrap(),
            audio_payload(&original, FileKind::Flac).unwrap()
        );
        for name in [
            "VORBIS_COMMENT",
            "APPLICATION",
            "CUESHEET",
            "PICTURE",
            "PADDING",
        ] {
            assert!(
                scrubbed.removed.iter().any(|removed| removed == name),
                "{name}"
            );
        }
    }

    #[test]
    fn a_flac_with_only_stream_info_sets_the_last_block_flag() {
        let mut original = b"fLaC".to_vec();
        original.extend(flac_block(0, false, &streaminfo()));
        original.extend(flac_block(4, true, b"ARTIST=Secret Artist"));
        original.extend(flac_frames());
        let scrubbed = scrub_audio(&original, FileKind::Flac).unwrap();
        assert_eq!(scrubbed.bytes[4], 0x80);
        assert_eq!(&scrubbed.bytes[42..], &flac_frames()[..]);
    }

    #[test]
    fn a_flac_without_stream_info_first_is_refused() {
        let mut original = b"fLaC".to_vec();
        original.extend(flac_block(4, false, b"ARTIST=x"));
        original.extend(flac_block(0, true, &streaminfo()));
        original.extend(flac_frames());
        assert_eq!(
            scrub_audio(&original, FileKind::Flac),
            Err(ScrubError::Malformed)
        );
    }

    #[test]
    fn an_mp3_keeps_the_frames_byte_for_byte() {
        let original = tagged_mp3();
        let scrubbed = scrub_audio(&original, FileKind::Mp3).unwrap();
        assert_no_secret(&scrubbed.bytes);
        assert_eq!(scrubbed.bytes, mp3_frames(5));
        assert_eq!(
            audio_payload(&original, FileKind::Mp3).unwrap(),
            &scrubbed.bytes[..]
        );
        for name in ["ID3v2", "APE", "Lyrics3", "ID3v1"] {
            assert!(
                scrubbed.removed.iter().any(|removed| removed == name),
                "{name}"
            );
        }
    }
    // scenario: An audio file with an unknown layout is refused

    #[test]
    fn an_mp3_with_text_between_frames_is_refused() {
        let mut original = mp3_frames(2);
        original.extend_from_slice(b"Secret Artist");
        original.extend(mp3_frames(2));
        assert_eq!(
            scrub_audio(&original, FileKind::Mp3),
            Err(ScrubError::Malformed)
        );
    }

    #[test]
    fn an_untagged_mp3_with_a_short_last_frame_is_kept() {
        let mut original = mp3_frames(3);
        original.truncate(original.len() - 100);
        let scrubbed = scrub_audio(&original, FileKind::Mp3).unwrap();
        assert_eq!(scrubbed.bytes, original);
        assert!(scrubbed.removed.is_empty());
    }
    // scenario: An Ogg file is refused

    #[test]
    fn ogg_is_refused() {
        assert_eq!(
            scrub_audio(b"OggS\0\x02", FileKind::Ogg),
            Err(ScrubError::Unsupported(FileKind::Ogg))
        );
    }

    #[test]
    fn a_scrub_is_idempotent() {
        for (bytes, kind) in [
            (tagged_wav(), FileKind::Wav),
            (tagged_flac(), FileKind::Flac),
            (tagged_mp3(), FileKind::Mp3),
        ] {
            let once = scrub_audio(&bytes, kind).unwrap();
            let twice = scrub_audio(&once.bytes, kind).unwrap();
            assert_eq!(twice.bytes, once.bytes);
            assert!(twice.removed.is_empty(), "{kind:?}: {:?}", twice.removed);
        }
    }

    proptest::proptest! {
        #[test]
        fn malformed_audio_never_panics(
            selector in 0u8..3,
            body in proptest::collection::vec(proptest::num::u8::ANY, 0..600),
        ) {
            let (kind, magic): (FileKind, &[u8]) = match selector {
                0 => (FileKind::Wav, b"RIFF\xff\xff\x00\x00WAVE"),
                1 => (FileKind::Flac, b"fLaC"),
                _ => (FileKind::Mp3, b"ID3\x04\x00\x10"),
            };
            for bytes in [body.clone(), [magic, &body].concat()] {
                if let Ok(scrubbed) = scrub_audio(&bytes, kind) {
                    proptest::prop_assert!(scrubbed.bytes.len() <= bytes.len() + 1);
                    proptest::prop_assert_eq!(
                        audio_payload(&scrubbed.bytes, kind).ok(),
                        audio_payload(&bytes, kind).ok()
                    );
                }
            }
        }

        #[test]
        fn any_tag_text_is_removed_and_the_audio_is_kept(
            text in "[A-Za-z ]{1,40}",
            frames in 1usize..6,
        ) {
            let mut wav_info = b"INFO".to_vec();
            wav_info.extend(riff_chunk(b"IART", text.as_bytes()));
            let wav = riff(&[
                riff_chunk(b"fmt ", &fmt_body()),
                riff_chunk(b"LIST", &wav_info),
                riff_chunk(b"data", &pcm(frames * 9)),
            ]);
            let mut flac = b"fLaC".to_vec();
            flac.extend(flac_block(0, false, &streaminfo()));
            flac.extend(flac_block(4, true, text.as_bytes()));
            flac.extend(flac_frames());
            let mut mp3 = b"ID3\x03\x00\x00".to_vec();
            mp3.extend_from_slice(&syncsafe(text.len() as u32));
            mp3.extend_from_slice(text.as_bytes());
            mp3.extend(mp3_frames(frames));
            let expected: [(Vec<u8>, FileKind, Vec<u8>); 3] = [
                (wav, FileKind::Wav, pcm(frames * 9)),
                (flac, FileKind::Flac, flac_frames()),
                (mp3, FileKind::Mp3, mp3_frames(frames)),
            ];
            for (bytes, kind, payload) in expected {
                let scrubbed = scrub_audio(&bytes, kind).unwrap();
                proptest::prop_assert_eq!(audio_payload(&scrubbed.bytes, kind).unwrap(), &payload[..]);
                proptest::prop_assert_eq!(scrubbed.removed.len(), 1);
            }
        }
    }
}

// Kani bounded checks (MSW-182). The walkers use index arithmetic; these
// harnesses prove the pieces that decide each step. Run `scripts/kani.sh`.
#[cfg(kani)]
mod kani_proofs {
    use super::*;

    /// Every valid MPEG header gives a frame of 24 to 2881 bytes, so the frame
    /// walk always moves past the 4-byte header and never stalls.
    #[kani::proof]
    fn an_mpeg_frame_always_moves_the_walk_forward() {
        let header: [u8; 4] = kani::any();
        if let Some(length) = mpeg_frame_length(header) {
            kani::assert(length >= 24, "a frame is longer than its header");
            kani::assert(length <= 2881, "a frame has a bounded length");
        }
    }

    /// A syncsafe integer is valid only without high bits and fits in 28 bits.
    #[kani::proof]
    #[kani::unwind(5)]
    fn a_syncsafe_size_is_total_and_bounded() {
        let bytes: [u8; 4] = kani::any();
        match syncsafe(&bytes) {
            Ok(value) => {
                kani::assert(value < 1 << 28, "the value fits in 28 bits");
                kani::assert(bytes.iter().all(|byte| byte & 0x80 == 0), "no high bit");
            }
            Err(error) => {
                kani::assert(error == ScrubError::Malformed, "only a high bit fails");
                kani::assert(bytes.iter().any(|byte| byte & 0x80 != 0), "a high bit");
            }
        }
    }
}
