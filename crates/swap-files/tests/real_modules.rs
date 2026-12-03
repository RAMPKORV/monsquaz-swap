//! The readers and the scrub on real modules.
//!
//! The fixtures of the other tests are written by hand, and a hand-written
//! fixture can repeat the mistake of the code that reads it: the scrub once
//! took the name of an IT sample from the offset of its length, and every
//! fixture had the name at that same wrong offset. A file that a real tracker
//! wrote has no such blind spot.
//!
//! Set `SWAP_REAL_MODULES` to a directory of modules (.it, .mptm, .xm, .mod,
//! .s3m, .mtm, .669). `scripts/real-modules.sh` fetches a small public corpus
//! and runs this test. Without the variable, or without `openmpt123`, the
//! test passes and checks nothing.
//!
//! For each file the test checks:
//! - the scrub accepts the file;
//! - the render of the scrubbed file is identical, with every name kept and
//!   with every name blanked;
//! - the scrub changes no byte count;
//! - a profile, when the format has one, never has more samples than the
//!   slots that `openmpt123 --info` counts.

use std::path::Path;

use swap_files::policy::detect_kind;
use swap_files::{
    NameGuard, OpenMptRenderer, compare_audio, executable_on_path, module_facts, module_profile,
    scrub_metadata,
};

const EXTENSIONS: &[&str] = &["it", "mptm", "xm", "mod", "s3m", "mtm", "669"];

// scenario: A file from a real tracker plays the same after the scrub
#[test]
fn every_real_module_plays_the_same_after_the_scrub() {
    let Some(directory) = std::env::var_os("SWAP_REAL_MODULES") else {
        return;
    };
    let Some(binary) = executable_on_path() else {
        return;
    };
    let renderer = OpenMptRenderer::default();
    let mut checked = 0;
    let mut failures = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(Path::new(&directory))
        .expect("SWAP_REAL_MODULES must be a directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        let Some(extension) = path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
        else {
            continue;
        };
        if !EXTENSIONS.contains(&extension.as_str()) {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap();
        let kind = detect_kind(&bytes, &extension);
        checked += 1;

        let profile = module_profile(&bytes, kind);
        let slots = module_facts(Some(&binary), &bytes, kind).and_then(|facts| facts.samples);
        if let (Some(profile), Some(slots)) = (&profile, slots)
            && profile.samples.len() as u32 > slots
        {
            failures.push(format!(
                "{name}: the profile has more samples than the file"
            ));
        }
        // A sender whose names are every name of the file: every name goes.
        let names: Vec<String> = profile
            .iter()
            .flat_map(|profile| {
                profile
                    .samples
                    .iter()
                    .map(|sample| sample.name.clone())
                    .chain(profile.instruments.iter().cloned())
            })
            .collect();
        let every_name = NameGuard::for_sender(names.iter().map(String::as_str));
        for (label, guard) in [
            ("names kept", NameGuard::none()),
            ("names blanked", every_name),
        ] {
            let scrubbed = match scrub_metadata(&bytes, kind, &guard) {
                Ok(scrubbed) => scrubbed,
                Err(error) => {
                    failures.push(format!("{name} ({label}): the scrub refused it: {error}"));
                    continue;
                }
            };
            if scrubbed.bytes.len() != bytes.len() {
                failures.push(format!("{name} ({label}): the size changed"));
            }
            match compare_audio(&renderer, &bytes, &scrubbed.bytes, &extension, 5) {
                Ok(ab) if ab.audio_matches => {}
                Ok(_) => failures.push(format!("{name} ({label}): the audio changed")),
                Err(error) => failures.push(format!("{name} ({label}): no render: {error}")),
            }
        }
    }
    assert!(checked > 0, "SWAP_REAL_MODULES holds no module");
    assert!(
        failures.is_empty(),
        "{} of {checked} real modules failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("real modules: {checked} checked, all play the same after the scrub");
}
