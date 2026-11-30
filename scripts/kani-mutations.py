#!/usr/bin/env python3
"""Known-bad variants for the eight Kani harnesses (D-075, MSW-135, MSW-182).

Each case works in a generated scratch copy of the source tree at
`target/kani-mutations/scratch`, breaks one guard there, runs the matching
harness, and requires the named failed check. The real checkout is never
edited, so a SIGKILL cannot leave product source mutated. A SIGKILL can leave
the scratch copy mutated; the next run refreshes it from the real checkout.

Run with `scripts/kani.sh --mutations` or directly. This is a local evidence
run, not a CI gate: a correct run takes several minutes.
"""

from __future__ import annotations

import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOG_DIR = ROOT / "target" / "kani-mutations"
SCRATCH = LOG_DIR / "scratch"


@dataclass(frozen=True)
class Mutation:
    name: str
    path: str
    old: str
    new: str
    package: str
    harness: str
    expected: str
    extra: tuple[str, ...] = ()

    def run(self) -> bool:
        path = SCRATCH / self.path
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
            cwd=SCRATCH,
            text=True,
            capture_output=True,
        )
        output = result.stdout + result.stderr
        log.write_text(output)
        if "VERIFICATION:- FAILED" in output and self.expected in output:
            print(f"   detected: {self.name} ({self.expected})")
            return True
        print(
            f"   NOT DETECTED: {self.name}; expected {self.expected!r}; "
            f"see {log.relative_to(ROOT)}",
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
        expected="a safe segment fits the bound",
        extra=("--no-default-features",),
    ),
    Mutation(
        name="detect-kind-bounds",
        path="crates/swap-files/src/policy.rs",
        old="    if bytes.len() >= 4 && &bytes[..4] == b\"IMPM\" {",
        new="    if &bytes[..4] == b\"IMPM\" {",
        package="swap-files",
        harness="detect_kind_is_total_for_a_short_prefix",
        expected="index out of bounds",
    ),
    Mutation(
        name="checked-add-overflow",
        path="crates/swap-files/src/scrub.rs",
        old="    left.checked_add(right).ok_or(ScrubError::OutOfBounds)",
        new="    Ok(left.wrapping_add(right))",
        package="swap-files",
        harness="the_size_arithmetic_is_exact",
        expected="a successful add cannot overflow",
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
        expected="only an out-of-bounds range fails",
    ),
    Mutation(
        name="mpeg-free-format",
        path="crates/swap-files/src/audio.rs",
        old="if version == 1 || layer == 0 || bitrate_index == 0 || bitrate_index == 15",
        new="if version == 1 || layer == 0 || bitrate_index == 15",
        package="swap-files",
        harness="an_mpeg_frame_always_moves_the_walk_forward",
        expected="a frame is longer than its header",
    ),
    Mutation(
        name="syncsafe-high-bit",
        path="crates/swap-files/src/audio.rs",
        old="""    if bytes.iter().any(|byte| byte & 0x80 != 0) {
        return Err(ScrubError::Malformed);
    }
""",
        new="",
        package="swap-files",
        harness="a_syncsafe_size_is_total_and_bounded",
        expected="the value fits in 28 bits",
    ),
    Mutation(
        name="group-sizes-overflow",
        path="crates/swap-core/src/groups.rs",
        old="                *last += remaining as u32;",
        new="                let _ = last;",
        package="swap-core",
        harness="group_sizes_cover_the_roster",
        expected="no participant disappears",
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
        expected="a cadence is at least one round",
    ),
]


def refresh_scratch() -> None:
    """Copy the manifests and source trees into the generated scratch root.

    The scratch `target/` is kept, so repeated runs reuse the Kani build cache.
    Only source paths are overwritten.
    """
    SCRATCH.mkdir(parents=True, exist_ok=True)
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy2(ROOT / name, SCRATCH / name)
    for name in ("crates", "src-tauri"):
        shutil.copytree(
            ROOT / name,
            SCRATCH / name,
            dirs_exist_ok=True,
            ignore=shutil.ignore_patterns("target"),
        )


def main() -> int:
    version = subprocess.run(
        ["kani", "--version"], text=True, capture_output=True
    )
    if version.returncode != 0 or "0.68.0" not in version.stdout:
        print("kani 0.68.0 is required; run `kani --version`", file=sys.stderr)
        return 1
    refresh_scratch()
    failed = [mutation.name for mutation in MUTATIONS if not mutation.run()]
    if failed:
        print(f"kani mutations: NOT DETECTED: {', '.join(failed)}", file=sys.stderr)
        return 1
    print(f"kani mutations: all {len(MUTATIONS)} detected")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
