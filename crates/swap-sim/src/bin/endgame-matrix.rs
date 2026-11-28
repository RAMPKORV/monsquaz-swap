//! Run the endgame simulation matrix and write the reports.
//!
//! ```text
//! cargo run -p swap-sim --bin endgame-matrix -- --smoke
//! cargo run -p swap-sim --bin endgame-matrix -- --full \
//!   --out target/endgame-matrix --doc docs/generated/ENDGAME_MATRIX.md
//! ```

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use swap_sim::matrix::{MatrixConfig, MatrixReport, run_matrix};

fn main() -> ExitCode {
    let mut config = MatrixConfig::smoke();
    let mut out = PathBuf::from("target/endgame-matrix");
    let mut doc: Option<PathBuf> = None;
    let mut sizes: Option<Vec<usize>> = None;
    let mut shapes: Option<Vec<String>> = None;
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--smoke" => config = MatrixConfig::smoke(),
            "--full" => config = MatrixConfig::full(),
            "--size" => {
                let Some(value) = args.next().and_then(|value| value.parse::<usize>().ok()) else {
                    eprintln!("--size needs a number");
                    return ExitCode::FAILURE;
                };
                sizes.get_or_insert_with(Vec::new).push(value);
            }
            "--shape" => {
                let Some(value) = args.next() else {
                    eprintln!("--shape needs a name");
                    return ExitCode::FAILURE;
                };
                shapes.get_or_insert_with(Vec::new).push(value);
            }
            "--out" => {
                let Some(path) = args.next() else {
                    eprintln!("--out needs a directory");
                    return ExitCode::FAILURE;
                };
                out = PathBuf::from(path);
            }
            "--doc" => {
                let Some(path) = args.next() else {
                    eprintln!("--doc needs a file path");
                    return ExitCode::FAILURE;
                };
                doc = Some(PathBuf::from(path));
            }
            "--help" | "-h" => {
                println!(
                    "endgame-matrix [--smoke|--full] [--size N] [--shape NAME] [--out DIR] [--doc FILE]\n\
                     --smoke  sizes 2, 3, 5, 8 (the CI matrix)\n\
                     --full   sizes 2, 3, 5, 8, 12, 20, 40 (the nightly matrix)\n\
                     --size   keep one size (repeatable)\n\
                     --shape  keep one shape (repeatable)"
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument: {other}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(sizes) = sizes {
        config.sizes = sizes;
    }
    if let Some(shapes) = shapes {
        let mut selected = Vec::new();
        for shape in swap_sim::matrix::Shape::ALL {
            if shapes.iter().any(|name| name == shape.name()) {
                selected.push(shape);
            }
        }
        if selected.is_empty() {
            eprintln!("no shape matched: {}", shapes.join(", "));
            return ExitCode::FAILURE;
        }
        config.shapes = selected;
    }
    if let Err(error) = fs::create_dir_all(&out) {
        eprintln!("cannot create {}: {error}", out.display());
        return ExitCode::FAILURE;
    }
    let report = run_matrix(&config);
    let json = report.to_json();
    if let Err(error) = fs::write(out.join("report.json"), &json) {
        eprintln!("cannot write the JSON report: {error}");
        return ExitCode::FAILURE;
    }
    let markdown = report.to_markdown();
    if let Err(error) = fs::write(out.join("report.md"), &markdown) {
        eprintln!("cannot write the Markdown report: {error}");
        return ExitCode::FAILURE;
    }
    if let Some(path) = &doc
        && let Err(error) = fs::write(path, &markdown)
    {
        eprintln!("cannot write {}: {error}", path.display());
        return ExitCode::FAILURE;
    }
    print_summary(&report);
    if report.all_passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn print_summary(report: &MatrixReport) {
    println!(
        "endgame matrix phase {}: {} cases, {} passed, {} failed, {} errors, {} determinism failures, {} ms",
        report.phase,
        report.summary.cases,
        report.summary.passed,
        report.summary.failed,
        report.summary.errors,
        report.summary.determinism_failures,
        report.summary.runtime_ms
    );
    for case in report.cases.iter().filter(|case| !case.passed()) {
        println!(
            "  FAIL {} size={} seed={} violations={}",
            case.shape,
            case.participants,
            case.seed,
            case.violations.len()
        );
        for violation in &case.violations {
            println!(
                "    {} at {} ({}): {}",
                violation.invariant, violation.at, violation.phase, violation.detail
            );
        }
    }
}
