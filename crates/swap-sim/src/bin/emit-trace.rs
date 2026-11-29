//! Emit the deterministic NDJSON trace set for TLA+ trace validation.
//!
//! ```text
//! cargo run -p swap-sim --bin emit-trace -- --out specs/tla/traces
//! ```
//!
//! The default roster is four participants. The default profile cycle covers
//! claim, submit, expire, skip before claim, and skip after claim.

use std::path::PathBuf;
use std::process::ExitCode;

use swap_sim::{SimulationConfig, run_traced};

fn main() -> ExitCode {
    let mut participants = 4usize;
    let mut out = PathBuf::from("specs/tla/traces");
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--participants" => {
                let Some(value) = args.next().and_then(|value| value.parse::<usize>().ok()) else {
                    eprintln!("--participants needs a number");
                    return ExitCode::FAILURE;
                };
                participants = value;
            }
            "--out" => {
                let Some(value) = args.next() else {
                    eprintln!("--out needs a directory");
                    return ExitCode::FAILURE;
                };
                out = PathBuf::from(value);
            }
            "--help" | "-h" => {
                println!(
                    "emit-trace [--participants N] [--out DIR]\n\
                     writes DIR/classic-N.claim.ndjson, .schedule.ndjson, and .reveal.ndjson"
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument: {other}");
                return ExitCode::FAILURE;
            }
        }
    }
    let config = SimulationConfig::new(participants);
    // The default profile cycle covers every traced claim action.
    let run = match run_traced(&config) {
        Ok(run) => run,
        Err(error) => {
            eprintln!("cannot run the simulation: {error}");
            return ExitCode::FAILURE;
        }
    };
    if !run.report.all_passed() {
        for check in run.report.checks.iter().filter(|check| !check.passed) {
            eprintln!("check failed: {}: {}", check.name, check.detail);
        }
        return ExitCode::FAILURE;
    }
    match run.traces.write_dir(&out) {
        Ok(paths) => {
            for path in paths {
                println!("wrote {}", path.display());
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("cannot write the trace: {error}");
            ExitCode::FAILURE
        }
    }
}
