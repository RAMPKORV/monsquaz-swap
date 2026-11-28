//! The endgame simulation matrix.
//!
//! The smoke matrix runs in pull-request CI. The full matrix runs nightly and
//! for the endgame campaign. Every cell runs twice with the same seed.

use swap_sim::matrix::{CaseSpec, MatrixConfig, Shape, case_seed, run_case, run_matrix};

fn assert_case_clean(report: &swap_sim::matrix::CaseReport) {
    assert!(
        report.passed(),
        "{} size={} seed={} failed: {:#?}",
        report.shape,
        report.participants,
        report.seed,
        report.violations
    );
    assert!(
        report.determinism,
        "{} size={} seed={} is not deterministic",
        report.shape, report.participants, report.seed
    );
}

fn one(shape: Shape, participants: usize) -> swap_sim::matrix::CaseReport {
    run_case(&CaseSpec {
        shape,
        participants,
        seed: case_seed(shape, participants),
    })
}

// scenario: The final exchange round uses the final duration
#[test]
fn the_classic_matrix_checks_the_final_round_window() {
    let report = one(Shape::ClassicStrict, 5);
    assert_case_clean(&report);
    assert_eq!(report.rounds, 4);
    assert_eq!(report.revealed_tracks, 5);
}

#[test]
fn the_reminder_shape_checks_the_ladder_and_the_quiet_gate() {
    let report = one(Shape::ClassicReminders, 5);
    assert_case_clean(&report);
    assert!(report.offers > 0);
}

#[test]
fn the_async_wave_shape_runs_more_than_one_wave() {
    let report = one(Shape::AsyncWaves, 5);
    assert_case_clean(&report);
    assert!(
        report.offers > report.participants,
        "{} offers for {} participants; the script must run both waves",
        report.offers,
        report.participants
    );
    assert_eq!(report.revealed_tracks, 5);
}

#[test]
fn the_smoke_matrix_passes_and_is_deterministic() {
    let report = run_matrix(&MatrixConfig::smoke());
    assert!(
        report.all_passed(),
        "the smoke matrix failed: {:#?}",
        report
            .cases
            .iter()
            .filter(|case| !case.passed())
            .collect::<Vec<_>>()
    );
    assert_eq!(report.summary.cases, 46);
    assert_eq!(report.summary.determinism_failures, 0);
    assert!(
        report.summary.runtime_ms < 120_000,
        "the smoke matrix is slow"
    );
}

#[test]
#[ignore = "the full endgame matrix; run nightly with --full"]
fn the_full_matrix_passes_and_is_deterministic() {
    let report = run_matrix(&MatrixConfig::full());
    assert!(
        report.all_passed(),
        "the full matrix failed: {:#?}",
        report
            .cases
            .iter()
            .filter(|case| !case.passed())
            .collect::<Vec<_>>()
    );
    assert_eq!(report.summary.determinism_failures, 0);
}
