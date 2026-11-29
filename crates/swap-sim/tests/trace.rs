//! Golden NDJSON traces for TLA+ trace validation (MSW-106).
//!
//! The golden files are the regression lock between the engine and
//! `specs/tla/SwapClaim.tla`, `SwapSchedule.tla`, and `SwapReveal.tla`. A
//! deliberate engine change regenerates the traces and the diff is reviewed
//! like a model change.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use swap_sim::trace::{FORBIDDEN_TRACE_FRAGMENTS, TRACE_FORMAT};
use swap_sim::{SimulationConfig, run_traced};

const NAMES: [&str; 3] = [
    "classic-4.claim.ndjson",
    "classic-4.schedule.ndjson",
    "classic-4.reveal.ndjson",
];

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../specs/tla/traces")
}

fn write_traces() -> (tempfile::TempDir, Vec<(String, Vec<u8>)>) {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let run = run_traced(&SimulationConfig::new(4)).expect("a traced simulation");
    assert!(
        run.report.all_passed(),
        "the traced simulation failed: {:#?}",
        run.report.checks
    );
    let paths = run
        .traces
        .write_dir(directory.path())
        .expect("the trace files");
    assert_eq!(paths.len(), NAMES.len());
    let files = NAMES
        .iter()
        .map(|name| {
            (
                (*name).to_string(),
                fs::read(directory.path().join(name)).expect("a trace file"),
            )
        })
        .collect();
    (directory, files)
}

#[test]
fn the_golden_traces_match_the_committed_files() {
    let (_directory, files) = write_traces();
    for (name, actual) in files {
        let expected = fs::read(golden_dir().join(&name)).unwrap_or_else(|error| {
            panic!(
                "cannot read the golden trace {}: {error}; \
                 run `cargo run -p swap-sim --bin emit-trace -- --out specs/tla/traces`",
                name
            )
        });
        assert_eq!(
            String::from_utf8_lossy(&expected),
            String::from_utf8_lossy(&actual),
            "the golden trace {name} is stale; regenerate it with \
             `cargo run -p swap-sim --bin emit-trace -- --out specs/tla/traces` and review the diff"
        );
    }
}

#[test]
fn a_fixed_seed_and_clock_produce_a_byte_identical_trace() {
    let (_first_directory, first) = write_traces();
    let (_second_directory, second) = write_traces();
    assert_eq!(first, second);
}

fn numeric_snowflake(value: &str) -> bool {
    let mut run = 0;
    for character in value.chars() {
        if character.is_ascii_digit() {
            run += 1;
            if run >= 17 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

fn check_identity_strings(value: &serde_json::Value, name: &str) {
    match value {
        serde_json::Value::String(text) => {
            assert!(
                !numeric_snowflake(text),
                "{name} contains a numeric snowflake in {text:?}"
            );
        }
        serde_json::Value::Array(items) => {
            for item in items {
                check_identity_strings(item, name);
            }
        }
        serde_json::Value::Object(entries) => {
            for (key, item) in entries {
                assert!(
                    !numeric_snowflake(key),
                    "{name} contains a numeric snowflake in {key:?}"
                );
                check_identity_strings(item, name);
            }
        }
        _ => {}
    }
}

#[test]
fn the_trace_carries_no_identity_or_path() {
    let (_directory, files) = write_traces();
    for (name, bytes) in files {
        let text = String::from_utf8(bytes).expect("UTF-8");
        for fragment in FORBIDDEN_TRACE_FRAGMENTS {
            assert!(
                !text.contains(fragment),
                "{name} contains the forbidden fragment {fragment:?}"
            );
        }
        let header: serde_json::Value =
            serde_json::from_str(text.lines().next().expect("a header")).expect("valid JSON");
        assert_eq!(header["format"].as_u64(), Some(u64::from(TRACE_FORMAT)));
        assert_eq!(header["kind"], "header");
        check_identity_strings(&header, &name);
        for line in text.lines().skip(1) {
            let step: serde_json::Value = serde_json::from_str(line).expect("valid JSON");
            for field in ["actor", "track", "event", "action"] {
                if let Some(value) = step.get(field) {
                    check_identity_strings(value, &name);
                }
            }
        }
    }
}

#[test]
fn every_model_action_has_a_golden_step() {
    let (_directory, files) = write_traces();
    let mut actions: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (_name, bytes) in files {
        let text = String::from_utf8(bytes).expect("UTF-8");
        let mut lines = text.lines();
        let header: serde_json::Value =
            serde_json::from_str(lines.next().expect("a header")).expect("valid JSON");
        let model = header["model"].as_str().expect("a model name").to_string();
        for line in lines {
            let step: serde_json::Value = serde_json::from_str(line).expect("valid JSON");
            actions
                .entry(model.clone())
                .or_default()
                .insert(step["action"].as_str().expect("an action").to_string());
        }
    }
    let expected = BTreeMap::from([
        (
            "SwapClaim".to_string(),
            BTreeSet::from([
                "OpenRound".to_string(),
                "Claim".to_string(),
                "Submit".to_string(),
                "Expire".to_string(),
                "SkipBefore".to_string(),
                "SkipAfter".to_string(),
            ]),
        ),
        (
            "SwapSchedule".to_string(),
            BTreeSet::from(["AssignPlan".to_string(), "Seal".to_string()]),
        ),
        (
            "SwapReveal".to_string(),
            BTreeSet::from([
                "OpenRound".to_string(),
                "Resolve".to_string(),
                "CompletePlan".to_string(),
                "VerifyCommitment".to_string(),
                "HostPress".to_string(),
                "Publish".to_string(),
            ]),
        ),
    ]);
    for (model, wanted) in expected {
        let actual = actions.get(&model).cloned().unwrap_or_default();
        assert_eq!(actual, wanted, "the {model} golden trace lost a step");
    }
}
