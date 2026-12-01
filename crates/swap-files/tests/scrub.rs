use std::process::Command;

use swap_files::{
    FileKind, NameGuard, OpenMptRenderer, compare_audio, prepare_module, render_preview,
    scrub_metadata, wav_audio_data,
};

/// The fixtures name their material "... secret" and "... Secret". A sender
/// with that name must lose every one of those names; any other sender keeps
/// them (D-108).
fn sender_named_secret() -> NameGuard {
    NameGuard::for_sender(["Secret"])
}

fn another_sender() -> NameGuard {
    NameGuard::for_sender(["Hana", "hana_k"])
}

fn mod_fixture() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"Leaky MOD Title");
    bytes.resize(20, 0);
    for index in 0..31 {
        let name = format!("Sample {index} secret");
        bytes.extend_from_slice(name.as_bytes());
        bytes.resize(20 + (index + 1) * 30, 0);
    }
    bytes.push(1);
    bytes.push(0);
    bytes.resize(20 + 31 * 30 + 2 + 128, 0);
    bytes[20 + 31 * 30 + 2] = 0;
    bytes.extend_from_slice(b"M.K.");
    bytes.resize(1084 + 1024, 0);
    bytes
}

/// A square wave: audible, and silent as soon as a header loses its length.
fn square_wave(length: usize) -> Vec<u8> {
    (0..length)
        .map(|index| if (index / 16) % 2 == 0 { 60u8 } else { 196u8 })
        .collect()
}

/// Where the text of the XM fixture is, so a test names a field, not a number.
struct Xm {
    bytes: Vec<u8>,
    instrument_name: std::ops::Range<usize>,
    sample_name: std::ops::Range<usize>,
    sample_length: std::ops::Range<usize>,
}

/// A real XM layout, as FastTracker 2 writes it: the header, one pattern that
/// plays one note, one instrument with its full 263-byte header, then the
/// sample header, then the audio. The sample header follows the instrument
/// header; it is not inside it.
fn xm_fixture() -> Xm {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"Extended Module: ");
    bytes.extend_from_slice(b"Leaky XM Title      ");
    bytes.push(0x1A);
    bytes.extend_from_slice(b"FastTracker v2.00   ");
    bytes.extend_from_slice(&0x0104u16.to_le_bytes());
    bytes.extend_from_slice(&276u32.to_le_bytes());
    // Song length, restart, channels, patterns, instruments, flags, speed, BPM.
    for value in [1u16, 0, 2, 1, 1, 1, 6, 125] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.resize(336, 0);

    // One pattern: row 0 plays C-4 with instrument 1 on channel 1.
    let mut rows = vec![0x83, 49, 1, 0x80];
    rows.extend(std::iter::repeat_n(0x80, 63 * 2));
    bytes.extend_from_slice(&9u32.to_le_bytes());
    bytes.push(0);
    bytes.extend_from_slice(&64u16.to_le_bytes());
    bytes.extend_from_slice(&(rows.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&rows);

    let instrument = bytes.len();
    bytes.extend_from_slice(&263u32.to_le_bytes());
    bytes.extend_from_slice(b"Instrument Secret     ");
    bytes.push(0);
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&40u32.to_le_bytes());
    bytes.resize(instrument + 263, 0);

    // The audio is 8-bit and delta-coded.
    let wave = square_wave(4_000);
    let mut previous = 0u8;
    let audio: Vec<u8> = wave
        .iter()
        .map(|value| {
            let delta = value.wrapping_sub(previous);
            previous = *value;
            delta
        })
        .collect();
    let sample = bytes.len();
    bytes.extend_from_slice(&(audio.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&[64, 0, 0, 128, 0, 0]);
    bytes.extend_from_slice(b"Sample Secret         ");
    bytes.extend_from_slice(&audio);
    Xm {
        bytes,
        instrument_name: instrument + 4..instrument + 26,
        sample_name: sample + 18..sample + 40,
        sample_length: sample..sample + 4,
    }
}

/// Where the text of the IT fixture with a sample is.
struct It {
    bytes: Vec<u8>,
    sample_name: std::ops::Range<usize>,
    sample_length: std::ops::Range<usize>,
    file_name: std::ops::Range<usize>,
}

/// A real IT layout in sample mode: the header, one order, one sample header
/// (`IMPS`), one pattern that plays one note, then the audio. The name of a
/// sample is at 0x14 of its header, and its length is at 0x30.
fn it_with_sample() -> It {
    let mut bytes = vec![0u8; 0xC0];
    bytes[..4].copy_from_slice(b"IMPM");
    bytes[4..17].copy_from_slice(b"Leaky IT Song");
    bytes[0x20..0x22].copy_from_slice(&2u16.to_le_bytes()); // orders
    bytes[0x24..0x26].copy_from_slice(&1u16.to_le_bytes()); // samples
    bytes[0x26..0x28].copy_from_slice(&1u16.to_le_bytes()); // patterns
    bytes[0x28..0x2A].copy_from_slice(&0x0214u16.to_le_bytes());
    bytes[0x2A..0x2C].copy_from_slice(&0x0214u16.to_le_bytes());
    bytes[0x2C..0x2E].copy_from_slice(&1u16.to_le_bytes()); // stereo, sample mode
    bytes[0x30] = 128;
    bytes[0x31] = 48;
    bytes[0x32] = 6;
    bytes[0x33] = 125;
    bytes[0x34] = 128;
    for index in 0..64 {
        bytes[0x40 + index] = 32;
    }
    bytes[0x80..0xC0].fill(64);
    bytes.extend_from_slice(&[0, 255]);
    let tables = bytes.len();
    bytes.extend_from_slice(&[0u8; 8]);

    let sample = bytes.len();
    bytes[tables..tables + 4].copy_from_slice(&(sample as u32).to_le_bytes());
    let audio = square_wave(4_000);
    let mut header = vec![0u8; 0x50];
    header[..4].copy_from_slice(b"IMPS");
    header[4..14].copy_from_slice(b"SECRET.WAV");
    header[0x11] = 64; // global volume
    header[0x12] = 0x01; // the sample has audio: 8-bit, not compressed
    header[0x13] = 64; // default volume
    header[0x14..0x14 + 13].copy_from_slice(b"Sample Secret");
    header[0x2E] = 0x00; // unsigned 8-bit audio
    header[0x30..0x34].copy_from_slice(&(audio.len() as u32).to_le_bytes());
    header[0x3C..0x40].copy_from_slice(&8_363u32.to_le_bytes());
    bytes.extend_from_slice(&header);

    let pattern = bytes.len();
    bytes[tables + 4..tables + 8].copy_from_slice(&(pattern as u32).to_le_bytes());
    // Row 0: channel 1, a note and an instrument. Then 63 empty rows.
    let mut rows = vec![0x81, 0x03, 60, 1, 0];
    rows.extend(std::iter::repeat_n(0, 63));
    bytes.extend_from_slice(&(rows.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&64u16.to_le_bytes());
    bytes.extend_from_slice(&[0u8; 4]);
    bytes.extend_from_slice(&rows);

    let data = bytes.len();
    bytes[sample + 0x48..sample + 0x4C].copy_from_slice(&(data as u32).to_le_bytes());
    bytes.extend_from_slice(&audio);
    It {
        bytes,
        sample_name: sample + 0x14..sample + 0x14 + 26,
        sample_length: sample + 0x30..sample + 0x34,
        file_name: sample + 4..sample + 16,
    }
}

fn it_fixture() -> Vec<u8> {
    let mut bytes = vec![0u8; 0xC0];
    bytes[..4].copy_from_slice(b"IMPM");
    bytes[4..17].copy_from_slice(b"Leaky IT Song");
    bytes[0x20..0x22].copy_from_slice(&1u16.to_le_bytes());
    bytes[0x24..0x26].copy_from_slice(&0u16.to_le_bytes());
    bytes[0x26..0x28].copy_from_slice(&1u16.to_le_bytes());
    bytes[0x30] = 128;
    bytes[0x31] = 48;
    bytes[0x32] = 6;
    bytes[0x33] = 125;
    for index in 0..32 {
        bytes[0x40 + index * 2] = 32;
    }
    bytes[0x80..0xC0].fill(64);
    bytes.push(0);
    let pattern_offset = bytes.len() as u32 + 4;
    bytes.extend_from_slice(&pattern_offset.to_le_bytes());
    bytes.extend_from_slice(&[0u8; 64]);
    bytes
}

fn s3m_fixture() -> Vec<u8> {
    let mut bytes = vec![0u8; 96];
    bytes[..14].copy_from_slice(b"Leaky S3M Song");
    bytes[0x1C] = 0x1A;
    bytes[0x1D] = 0x10;
    bytes[0x20..0x22].copy_from_slice(&1u16.to_le_bytes());
    bytes[0x22..0x24].copy_from_slice(&0u16.to_le_bytes());
    bytes[0x24..0x26].copy_from_slice(&1u16.to_le_bytes());
    bytes[0x28..0x2A].copy_from_slice(&0x1320u16.to_le_bytes());
    bytes[0x2A..0x2C].copy_from_slice(&2u16.to_le_bytes());
    bytes[0x2C..0x30].copy_from_slice(b"SCRM");
    bytes[0x30] = 64;
    bytes[0x31] = 6;
    bytes[0x32] = 125;
    bytes.push(0);
    bytes.extend_from_slice(&(112u16 / 16).to_le_bytes());
    bytes.resize(112, 0);
    bytes.extend_from_slice(&66u16.to_le_bytes());
    bytes.extend_from_slice(&[0x20u8; 64]);
    bytes
}

fn mtm_fixture() -> Vec<u8> {
    let mut bytes = vec![0u8; 0x42 + 37 + 128 + 64 + 10];
    bytes[..3].copy_from_slice(b"MTM");
    bytes[3] = 0x10;
    bytes[4..18].copy_from_slice(b"Leaky MTM Song");
    bytes[0x1C..0x1E].copy_from_slice(&10u16.to_le_bytes());
    bytes[0x1E] = 1;
    bytes[0x42..0x57].copy_from_slice(b"Secret MTM Sample....");
    bytes[0x42 + 37 + 128 + 64..].copy_from_slice(b"secret com");
    bytes
}

fn openmpt_available() -> bool {
    Command::new("openmpt123")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn probe(bytes: &[u8], extension: &str) -> bool {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(format!("probe.{extension}"));
    std::fs::write(&path, bytes).unwrap();
    Command::new("openmpt123")
        .arg("--probe")
        .arg(&path)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

// TODO(scenario): The scrub keeps the sample names and the instrument names (D-108, proposal pending approval)
#[test]
fn the_mod_scrub_removes_the_song_name_and_keeps_every_sample_name() {
    let original = mod_fixture();
    let scrubbed = scrub_metadata(&original, FileKind::Mod, &another_sender()).unwrap();
    assert!(scrubbed.summary.song_name);
    assert_eq!(scrubbed.summary.sample_names, 0);
    assert!(scrubbed.bytes[..20].iter().all(|byte| *byte == 0));
    for index in 0..31 {
        let start = 20 + index * 30;
        assert_eq!(
            scrubbed.bytes[start..start + 22],
            original[start..start + 22],
            "sample {index} keeps its name"
        );
    }
    assert_eq!(&scrubbed.bytes[1080..1084], b"M.K.");
}

// TODO(scenario): The scrub blanks a name that holds the sender's own name (D-108, proposal pending approval)
#[test]
fn the_mod_scrub_blanks_every_name_that_holds_the_senders_name() {
    let original = mod_fixture();
    let scrubbed = scrub_metadata(&original, FileKind::Mod, &sender_named_secret()).unwrap();
    assert_eq!(scrubbed.summary.sample_names, 31);
    for index in 0..31 {
        let start = 20 + index * 30;
        assert!(
            scrubbed.bytes[start..start + 22]
                .iter()
                .all(|byte| *byte == 0)
        );
    }
    assert_eq!(&scrubbed.bytes[1080..1084], b"M.K.");
}

#[test]
fn the_xm_scrub_blanks_the_song_name_in_place_and_keeps_the_names() {
    let xm = xm_fixture();
    let scrubbed = scrub_metadata(&xm.bytes, FileKind::Xm, &another_sender()).unwrap();
    assert!(scrubbed.summary.song_name);
    // The song name keeps its shape, and the tracker name stays: a player
    // reads both to choose how it plays the file.
    assert_eq!(&scrubbed.bytes[17..37], b"----- -- -----      ");
    assert_eq!(&scrubbed.bytes[38..58], b"FastTracker v2.00   ");
    assert!(!scrubbed.summary.tracker_name);
    assert_eq!(scrubbed.summary.instrument_names, 0);
    assert_eq!(scrubbed.summary.sample_names, 0);
    assert_eq!(
        scrubbed.bytes[xm.instrument_name.clone()],
        xm.bytes[xm.instrument_name.clone()]
    );
    assert_eq!(
        scrubbed.bytes[xm.sample_name.clone()],
        xm.bytes[xm.sample_name.clone()]
    );

    // The sender's own name in both names: both are blanked in place.
    let guarded = scrub_metadata(&xm.bytes, FileKind::Xm, &sender_named_secret()).unwrap();
    assert_eq!(guarded.summary.instrument_names, 1);
    assert_eq!(guarded.summary.sample_names, 1);
    assert_eq!(
        &guarded.bytes[xm.instrument_name.clone()],
        b"---------- ------     "
    );
    assert_eq!(
        &guarded.bytes[xm.sample_name.clone()],
        b"------ ------         "
    );
    // Nothing but text changed: the length of the sample is where it was.
    assert_eq!(
        guarded.bytes[xm.sample_length.clone()],
        xm.bytes[xm.sample_length.clone()]
    );
    assert_eq!(guarded.bytes.len(), xm.bytes.len());
}

// The regression behind this file: the scrub once took the name of an IT
// sample from offset 0x20, where the header keeps the length and the loop. A
// real IT then lost its audio. The name is at 0x14.
#[test]
fn the_it_scrub_blanks_a_sample_name_and_never_its_length() {
    let it = it_with_sample();
    let kept = scrub_metadata(&it.bytes, FileKind::It, &another_sender()).unwrap();
    assert_eq!(kept.summary.sample_names, 0);
    assert_eq!(kept.summary.file_names, 1);
    assert_eq!(
        kept.bytes[it.sample_name.clone()],
        it.bytes[it.sample_name.clone()]
    );
    assert!(
        kept.bytes[it.file_name.clone()]
            .iter()
            .all(|byte| *byte == 0)
    );

    let guarded = scrub_metadata(&it.bytes, FileKind::It, &sender_named_secret()).unwrap();
    assert_eq!(guarded.summary.sample_names, 1);
    assert!(
        guarded.bytes[it.sample_name.clone()]
            .iter()
            .all(|byte| *byte == 0)
    );
    assert_eq!(
        guarded.bytes[it.sample_length.clone()],
        it.bytes[it.sample_length.clone()],
        "the length of the sample must not change"
    );
    // Every byte after the name is as it was.
    assert_eq!(
        guarded.bytes[it.sample_name.end..],
        it.bytes[it.sample_name.end..]
    );
}

#[test]
fn the_it_and_s3m_song_names_are_removed() {
    let it = scrub_metadata(&it_fixture(), FileKind::It, &another_sender()).unwrap();
    assert!(it.summary.song_name);
    assert!(it.bytes[4..30].iter().all(|byte| *byte == 0));

    let s3m = scrub_metadata(&s3m_fixture(), FileKind::S3m, &another_sender()).unwrap();
    assert!(s3m.summary.song_name);
    assert!(s3m.bytes[..28].iter().all(|byte| *byte == 0));

    let mptm = scrub_metadata(&it_fixture(), FileKind::Mptm, &another_sender()).unwrap();
    assert!(mptm.summary.song_name);
    assert!(mptm.bytes[4..30].iter().all(|byte| *byte == 0));
}

#[test]
fn the_fixtures_are_valid_modules_before_and_after_the_scrub() {
    if !openmpt_available() {
        return;
    }
    for (bytes, kind, extension) in [
        (mod_fixture(), FileKind::Mod, "mod"),
        (xm_fixture().bytes, FileKind::Xm, "xm"),
        (it_fixture(), FileKind::It, "it"),
        (it_with_sample().bytes, FileKind::It, "it"),
        (s3m_fixture(), FileKind::S3m, "s3m"),
        (mtm_fixture(), FileKind::Mtm, "mtm"),
    ] {
        assert!(probe(&bytes, extension), "fixture must load before scrub");
        // Both scrubs give a module that loads: every name kept, and every
        // name blanked.
        for guard in [another_sender(), sender_named_secret()] {
            let scrubbed = scrub_metadata(&bytes, kind, &guard).unwrap();
            assert!(
                probe(&scrubbed.bytes, extension),
                "scrubbed fixture must load"
            );
        }
    }
}

// scenario: Metadata is scrubbed and checked
#[test]
fn a_real_render_accepts_the_scrub_and_changes_only_metadata() {
    if !openmpt_available() {
        return;
    }
    let renderer = OpenMptRenderer::default();
    let original = mod_fixture();
    let prepared = prepare_module(
        &renderer,
        &original,
        FileKind::Mod,
        "mod",
        2,
        &sender_named_secret(),
    )
    .unwrap();
    assert!(prepared.audio_matches);
    assert!(prepared.summary.changed());
    assert_ne!(prepared.sha256, prepared.original_sha256);

    let ab = compare_audio(&renderer, &original, &prepared.bytes, "mod", 2).unwrap();
    assert!(ab.audio_matches);
    assert_eq!(ab.original_audio_sha256, ab.scrubbed_audio_sha256);

    let preview = render_preview(&renderer, &prepared.bytes, "mod", 2).unwrap();
    assert!(!wav_audio_data(&preview).unwrap().is_empty());
}

#[test]
fn the_mtm_render_also_matches_after_the_scrub() {
    if !openmpt_available() {
        return;
    }
    let renderer = OpenMptRenderer::default();
    let original = mtm_fixture();
    let scrubbed = scrub_metadata(&original, FileKind::Mtm, &sender_named_secret()).unwrap();
    let ab = compare_audio(&renderer, &original, &scrubbed.bytes, "mtm", 2).unwrap();
    assert!(ab.audio_matches);
}

// TODO(scenario): A file from a real tracker plays the same after the scrub (MSW-303, proposal pending approval)
#[test]
fn a_playable_xm_and_it_sound_the_same_after_every_name_is_blanked() {
    if !openmpt_available() {
        return;
    }
    let renderer = OpenMptRenderer::default();
    let xm = xm_fixture();
    let it = it_with_sample();
    for (bytes, kind, extension, length) in [
        (&xm.bytes, FileKind::Xm, "xm", xm.sample_length.clone()),
        (&it.bytes, FileKind::It, "it", it.sample_length.clone()),
    ] {
        for (sender, guard) in [
            ("another", another_sender()),
            ("secret", sender_named_secret()),
        ] {
            let scrubbed = scrub_metadata(bytes, kind, &guard).unwrap();
            let ab = compare_audio(&renderer, bytes, &scrubbed.bytes, extension, 2).unwrap();
            assert!(
                ab.audio_matches,
                "{extension}: the scrub changed the audio for the sender {sender}"
            );
        }
        // The control: the fixture is audible, so the check can fail. A
        // sample with no length is silent, and the render must differ.
        let mut damaged = bytes.clone();
        damaged[length].fill(0);
        let ab = compare_audio(&renderer, bytes, &damaged, extension, 2).unwrap();
        assert!(
            !ab.audio_matches,
            "{extension}: a sample with no length must sound different"
        );
    }
}
