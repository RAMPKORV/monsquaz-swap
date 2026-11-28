#!/usr/bin/env python3
"""Known-bad variants for the six Kani harnesses (D-075, MSW-135).

Each case breaks one guard in a scratch copy of the product source, runs the
matching harness, and requires Kani to report a failed check. The original file
is always restored; the bad copy is never committed.

Run with `scripts/kani.sh --mutations` or directly. This is a local evidence
run, not a CI gate: a correct run takes several minutes.
"""

from __future__ import annotations

import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOG_DIR = ROOT / "target" / "kani-mutations"


@dataclass(frozen=True)
class Mutation:
    name: str
    path: str
    old: str
    new: str
    package: str
    harness: str
    extra: tuple[str, ...] = ()

    def run(self) -> bool:
        path = ROOT / self.path
        original = path.read_text()
        if original.count(self.old) != 1:
            print(
                f"  MISSING PATTERN: {self.old!r} occurs "
                f"{original.count(self.old)} times in {self.path}",
                file=sys.stderr,
            )
            return False
        LOG_DIR.mkdir(parents=True, exist_ok=True)
        log = LOG_DIR / f"{self.name}.log"
        result = None
        try:
            path.write_text(original.replace(self.old, self.new, 1))
            command = [
                "cargo",
                "kani",
                "-p",
                self.package,
                *self.extra,
                "--harness",
                self.harness,
            ]
            print(f"== mutation: {self.name} ({self.harness})")
            result = subprocess.run(
                command,
                cwd=ROOT,
                text=True,
                capture_output=True,
            )
            log.write_text(result.stdout + result.stderr)
        finally:
            path.write_text(original)
        if result is None:
            print(f"   NOT STARTED: {self.name}", file=sys.stderr)
            return False
        if "VERIFICATION:- FAILED" in result.stdout + result.stderr:
            print(f"   detected: {self.name}")
            return True
        print(
            f"   NOT DETECTED: {self.name}; see {log.relative_to(ROOT)}",
            file=sys.stderr,
        )
        return False


MUTATIONS = [
    Mutation(
        name="custom-id-length",
        path="crates/swap-discord/src/custom_id.rs",
        old="""    !value.is_empty()
        && value.len() <= max
        && value""",
        new="""    !value.is_empty()
        && value""",
        package="swap-discord",
        harness="a_safe_segment_is_total_and_sound",
        extra=("--no-default-features",),
    ),
    Mutation(
        name="detect-kind-bounds",
        path="crates/swap-files/src/policy.rs",
        old="    if bytes.len() >= 4 && &bytes[..4] == b\"IMPM\" {",
        new="    if &bytes[..4] == b\"IMPM\" {",
        package="swap-files",
        harness="detect_kind_is_total_for_a_short_prefix",
    ),
    Mutation(
        name="checked-add-overflow",
        path="crates/swap-files/src/scrub.rs",
        old="    left.checked_add(right).ok_or(ScrubError::OutOfBounds)",
        new="    Ok(left.wrapping_add(right))",
        package="swap-files",
        harness="the_size_arithmetic_is_exact",
    ),
    Mutation(
        name="zero-bounds",
        path="crates/swap-files/src/scrub.rs",
        old="""    let end = offset.checked_add(length).ok_or(ScrubError::OutOfBounds)?;
    if end > bytes.len() {
        return Err(ScrubError::OutOfBounds);
    }""",
        new="""    let end = offset.checked_add(length).ok_or(ScrubError::OutOfBounds)?;
    if end >= bytes.len() {
        return Err(ScrubError::OutOfBounds);
    }""",
        package="swap-files",
        harness="zero_clears_only_an_in_bounds_range",
    ),
    Mutation(
        name="group-sizes-overflow",
        path="crates/swap-core/src/groups.rs",
        old="                *last += remaining as u32;",
        new="                let _ = last;",
        package="swap-core",
        harness="group_sizes_cover_the_roster",
    ),
    Mutation(
        name="cadence-zero",
        path="crates/swap-core/src/groups.rs",
        old="""    if rounds <= 1 {
        return 1;
    }""",
        new="""    if rounds <= 1 {
        return 0;
    }""",
        package="swap-core",
        harness="the_default_cadence_stays_in_range",
    ),
]


def main() -> int:
    version = subprocess.run(
        ["kani", "--version"], text=True, capture_output=True
    )
    if version.returncode != 0 or "0.68.0" not in version.stdout:
        print("kani 0.68.0 is required; run `kani --version`", file=sys.stderr)
        return 1
    failed = [mutation.name for mutation in MUTATIONS if not mutation.run()]
    if failed:
        print(f"kani mutations: NOT DETECTED: {', '.join(failed)}", file=sys.stderr)
        return 1
    print(f"kani mutations: all {len(MUTATIONS)} detected")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
