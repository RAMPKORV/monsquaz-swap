# Testing strategy

Prove the dangerous things first: scheduling invariants, anonymity, file
handling, and recovery. UI tests are valuable but not where the expensive bugs
live.

## Test pyramid

| Layer | Tools | What it proves | CI |
|---|---|---|---|
| Domain unit | `cargo test` in `swap-core` | state machines, invariants, scheduling primitives, scrub rules | every PR |
| Property | `proptest` | no-repeat, no-own-track, completeness, fairness, determinism | every PR (bounded cases) |
| Proof | Verus | pure Rust plan and certificate contracts | every PR for proof changes; full set by hand before a release |
| Inductive invariant | Apalache | the claim and delivery invariants hold after every step from every invariant state | every PR with a mapped change; wider roster by hand before a release |
| DB integration | `rusqlite` in-memory + temp files | migrations, constraints, transactions, ledger projection | every PR |
| Acceptance | `cucumber-rs` + fake Discord | user journeys and error paths against app services | every PR |
| Adapter contract | recorded Discord JSON / `wiremock` | Twilight request shapes, custom IDs, rate-limit handling | every PR |
| Simulation | `swap-sim` + fake clock/FS | long events, churn, groups, queue mode, adversarial leaks | manual before a release |
| UI component | Vitest + Testing Library | views, states, accessibility basics | every PR |
| E2E engine | `swap-e2e` + local Discord simulator | classic and queue journeys through Twilight, SQLite, files, and the scheduler | every PR |
| E2E browser | Playwright + HTTP bridge | the real React UI with real host commands, state, and Discord transport | every PR + release gate |
| Undefined behaviour | Miri | dependency and future-unsafe backstop; aliasing and out-of-bounds use in pure and codec code | manual before a release + path-filtered PR |
| Bounded safety | Kani | no panic, overflow, or out-of-bounds use inside an explicit input bound | manual before a release + path-filtered PR |
| Parser fuzzing | cargo-fuzz | panics, hangs, and memory blowups on hostile module, zip, and ID input | manual run before a release; PR builds only |
| Concurrency model | Loom | the inbound queue registry under every thread interleaving | manual before a release + path-filtered PR |
| Live smoke | dedicated test guild | bot-side Discord truth only | manual |

No live Discord bot in pull-request CI. Use the local Discord simulator and
recorded payloads. The simulator speaks the real HTTP and gateway shapes; a
Twilight upgrade must update the simulator contract tests.

## TDD loop

1. Write the Gherkin scenario in `specs/features/` (or update one).
2. Add the smallest failing test:
   - domain → Rust unit test in the crate;
   - invariant → `proptest`;
   - journey → cucumber-rs step;
   - adapter → contract test.
3. Run it and confirm it fails for the right reason.
4. Implement the minimum.
5. Refactor with tests green.
6. Run `scripts/check.sh`.

A bug fix must add a regression test that fails on the old code.

## Required properties

- No `(track, participant)` pair appears twice in the seen ledger.
- No participant is assigned their own track.
- At most one active holder per track and one active track per participant.
- Every active track is assigned, offered, or explicitly held with a reason.
- Same seed + roster + rules → byte-identical canonical schedule.
- Commit-reveal recomputes to the published commitment.
- Fill-ins are eligible (never seen, not owner, under budget).
- Group swaps never violate the global ledger.
- Deadlines are UTC instants; wall-clock display is correct across DST.
- Anonymity projection contains no author/title/comments before reveal.
- Public aggregates are suppressed below the k-threshold.
- Idempotent commands (claim, submit, advance, reveal) apply once.

## Mutation testing

Mutation testing changes one operator in the code and runs the tests. A mutant
that no test kills is a survivor. A survivor shows a test gap, not
automatically a bug.

- The job is `.github/workflows/mutants.yml`. It has no schedule; run it by
  hand (`gh workflow run mutants.yml`) before a release (D-119).
- The job tests `crates/swap-core/src` first. It tests the scheduler module
  `crates/swap-core/src/schedule.rs` after that.
- The reviewed scope and the exclusions are in `.cargo/mutants.toml`.
- The job uses cargo-mutants 27.1.0 and runs the tests of `swap-core` only.
- The job fails when a mutant survives or times out. The job is not part of
  `ci-gate` and it does not block a pull request.
- The job uploads `mutants.out/` as an artifact for 14 days.

The job has a 45-minute limit. The final local run took 4 minutes 26 seconds
with four jobs on a 24-core workstation. Expect 15 to 25 minutes on a 4-core runner.

Read the survivors:

1. Open `mutants.out/core/mutants.out/missed.txt` or
   `mutants.out/scheduler/mutants.out/missed.txt`.
2. Read the mutation diff in `diff/` and the cargo output in `logs/`.
3. Select one action:
   - Add the smallest test that kills the mutant.
   - Add a regex to `exclude_re` in `.cargo/mutants.toml` when the mutant is
     equivalent, and write the reason.
   - Raise the timeout or exclude the function when the mutation hangs.
4. Run `scripts/mutants.sh --core` or `scripts/mutants.sh --scheduler` to
   confirm the result.

Do not weaken a test to hide a survivor. Do not exclude a mutant without a
written reason. A higher-layer test in `swap-engine` can prove behaviour that
the domain tests do not prove. The nightly uses the domain tests only, so it
can report such a mutant as a survivor.

```bash
scripts/mutants.sh --check      # tool version and reviewed scope
scripts/mutants.sh --list       # every mutant in the nightly scope
scripts/mutants.sh --core       # swap-core, scheduler excluded
scripts/mutants.sh --scheduler  # scheduler module
scripts/mutants.sh              # both, in nightly order
```

The script stops with a clear message when cargo-mutants 27.1.0 is absent.

### Survivor triage result

The first full run on 2026-11-28 tested 347 mutants. It reported 94 survivors
and 6 timeouts. A later merge added the free-track code. The triage added
focused tests and line-specific exclusions. The final run tests 355 mutants:
336 caught, 19 unviable, 0 survivors, and 0 timeouts. `.cargo/mutants.toml`
documents all 35 excluded mutants: the 20 private bit-mixing and hash
operators and 15 mutants from this triage.

The triage added tests for:

- the ledger `mark` return value and the `is_empty` lifecycle;
- the queue tie-break seed, participant, and track dependence;
- group lookup, size overflow, cadence, warning boundaries, three-group
  rotation, short final phases, and the global-pool fallback;
- the scheduler balance report, cyclic fallback, balanced choice, ordered
  pair, matching preconditions, bounded PRNG use, small shuffles, even rest
  rotation for free tracks, and known deterministic schedules;
- the HMAC key-length boundary;
- every state-machine terminal state, the leaver restore, and the overdue
  restore path.

### Exclusion rule

Add an exclusion only when the mutation cannot change observable behaviour.

1. Name the exact file, line, and mutation. Do not exclude a file or a module.
2. Write the reason as a comment beside the regex.
3. Keep the tests that cover the surrounding behaviour.
4. Ask whether a participant, host, database row, or file can see a
   difference. If yes, add a test instead.

Use a timeout exclusion only when the mutation makes a loop non-terminating and
the original code terminates. Raise a timeout only when the code is correct but
slow. Do not exclude a module to make the job green.

## Assurance tools

These checks are too slow for every pull request. CI runs them in
`.github/workflows/assurance.yml`: a pull-request job when the matching path
changes, and a full manual job before a release (D-119). A skipped job counts as a success
in `ci-gate`.

| Tool | Scope | Bound | Trust boundary |
|---|---|---|---|
| Miri | `swap-core` ledger, state, reveal, queue, groups, one full schedule; the `swap-db` string codec; `swap-discord` custom IDs; `swap-files` scrub and intake policy | fixed cases and the ledger, reveal, queue, and scrub proptests; 4 proptest cases | The pinned nightly and Miri. The product has no unsafe code (the e2e bridge is the only unsafe block), so Miri is the dependency and future-unsafe backstop. Miri runs with `-Zmiri-disable-isolation` because proptest reads the current directory. SQLite FFI and child processes are outside Miri. |
| Kani | custom-ID segment predicate; `detect_kind`; checked size arithmetic; the in-bounds range clear; group sizes and cadence | 8-byte segment, 32-byte prefix, 64-person roster, 10,000 rounds, 16-byte slice | Kani 0.68.0, CBMC 6.11.0, the pinned toolchain, and the harness bounds. It proves safety, not functional correctness at scale. |
| cargo-fuzz | module-header scrub, zip intake, custom-ID parse, DM link parse | 60 seconds per target locally, 120 seconds nightly | In-memory bytes only. The targets read no file and open no socket. |
| Loom | `QueueRegistry` registration, stop, and drain | 2 threads | The product type is compiled with `--cfg loom` and uses Loom's `Arc`, `Mutex`, and `AtomicBool`. Tokio tasks, `Notify`, and SQLite are outside the model; `SwapDelivery.tla` covers the durable outbox. |

Each tool has a known-bad demonstration that fails and is not committed:

- Miri: an out-of-bounds `get_unchecked` read aborts with "unsafe precondition
  violated".
- Kani: `scripts/kani.sh --mutations` breaks one guard per harness and requires
  a failed check. For example, removing the segment length check fails "a safe
  segment fits the bound"; dropping the overflow participants fails "no
  participant disappears". All six variants are detected.
- cargo-fuzz: a seeded panic is found by the corpus entry.
- Loom: a stopped-flag check before the lock lets a queue survive the stop.

A check is not covered until its known-bad input fails. Record the run time and
the tool version in the pull request. Do not commit the bad input.

Local runtimes on a 24-core Linux host with a warm build cache: Miri `--all`
about 3 minutes 30 seconds (93 tests); Kani all eight harnesses about 5 minutes;
the eight Kani mutations about 4 minutes 30 seconds; Loom under one second after
its first build; cargo-fuzz about 61 seconds per target. The first Miri build
is much slower.

## Simulation

`swap-sim` is both a test harness and (later) a host dry-run.

- The endgame matrix (`crates/swap-sim/src/matrix.rs`) runs classic strict,
  flexible, group, capped, away, reminder, fill-in, leave, restore, and queue
  shapes. It asserts the hard invariants at the scripted checkpoints and again
  at the end of the run, and writes a JSON report and a Markdown summary. The
  smoke sizes are 2, 3, 5, and 8. The full sizes add 12, 20, and 40. The
  manual `endgame.yml` job runs the full sizes and uploads the summary as an
  artifact; the summary is not committed (D-119).
- Deterministic: virtual clock, seeded RNG streams, counter IDs, canonical JSON.
- Fake Discord: users, DMs, attachments, rate limits, `50007`, `50278`,
  `40003`, outages, duplicate events, CDN expiry.
- Fake FS: quota, partial writes, ENOSPC, path attacks.
- Profiles: fast, slow, forgetful, DM-closed, mobile-only, skipper, leaver,
  late seed, fill-in, adversarial, colluder, duplicate uploader, huge/corrupt
  file, timezone edge, lurker, spammer.
- Scenarios: classic, queue, groups/pool swaps, hidden/visible schedule,
  extensions, bot downtime, crash/restart, restore, mass dropout, duplicates,
  hostile files, tiny pool, double-host, partial reveal.
- Every failure gets a seed and a minimized scenario committed as a regression.

## File fixtures

- Generate tiny synthetic modules for each supported format with unique
  sentinel strings in song name, sample/instrument names, comments, AUTH, and
  tracker fields.
- Include a few CC0 real modules; never commit copyrighted or personal files.
- Scrub tests assert the sentinel is absent from the delivered bytes and from
  libopenmpt/openmpt123 metadata; A/B render must match PCM.
- Path traversal, extension mismatch, executable content, zip bomb, oversized
  file, and corrupt module are mandatory cases.

## Anonymity / adversarial tests

- Participant-facing DTO scan: no owner/author/original filename/title/comments.
- Delivered file metadata scan: no canary strings, original mtime, or path.
- Timing: delivery is batched; upload time is not a trigger.
- Public aggregates: k-anonymity check; no per-person counts before deadline.
- Reveal: order is HMAC-sorted, credits complete, fill-ins marked, skips
  anonymous by default.
- Host/co-host/stream-safe: mapping is hidden in stream mode; access is logged.
- Log scan: no token, no author IDs, no original filenames at default level.

## Commands

```bash
cargo test --workspace
cargo test -p swap-plan-check
cargo test -p swap-core
pnpm --dir ui test
pnpm --dir ui typecheck
scripts/check.sh
# Verus proof and conformance (dev-only toolchain)
crates/swap-plan-check/verus/conformance.sh
cargo test -p swap-acceptance --test cucumber
node scripts/trace-scenarios.mjs     # writes docs/generated/SCENARIO_COVERAGE.md
node scripts/shortcut-debt.mjs --check # shortcut form
scripts/requirements-check.sh        # writes docs/generated/REQUIREMENT_CONSISTENCY.md
scripts/miri.sh --all                # Miri, pinned nightly-2026-11-20
scripts/kani.sh                      # Kani 0.68.0, bounded harnesses
scripts/fuzz.sh --check              # build the fuzz targets
scripts/fuzz.sh --run                # 60 seconds per target
scripts/loom.sh                      # Loom queue model
scripts/kani.sh --mutations          # D-075: one broken variant per harness
```

## CI split

This list matches `.github/workflows/` on 2026-11-29. Update it in the same PR
when a workflow changes.

- **PR and push to `main` (`ci.yml`):**
  - tracker: rebuild from the ledger, `export --check`, `doctor --ci`
    (stale exports and open reviews fail the job), smoke tests;
  - spec gates: gate script tests, `scripts/ste-lint.mjs`,
    `scripts/trace-scenarios.mjs --check`,
    `scripts/shortcut-debt.mjs --check`, and
    `scripts/requirements-check.sh --check`;
  - UI: typecheck, Vitest, build;
  - design: `scripts/design-check.sh`;
  - Rust: fmt, clippy, `cargo test --workspace` (unit, property with bounded
    cases, DB, cucumber, simulation), the `setup_http` proxy test;
  - Tauri smoke build on Ubuntu and Windows;
  - E2E (`e2e.yml`): `cargo test -p swap-e2e` and the Playwright journeys;
  - formal (`formal.yml`, called from `ci.yml` and part of `ci-gate`): the
    TLA+ PR models, the mutation set, and the Apalache inductive checks when
    `scripts/formal/changed.mjs` reports a mapped change (pull requests
    only); otherwise the job is skipped and counts as success;
  - assurance (`assurance.yml`, called from `ci.yml` and part of `ci-gate`):
    Miri, Kani, the fuzz target build, and Loom when the matching path
    changes; otherwise the job is skipped and counts as success;
  - audit (`audit.yml`): `cargo audit` on a pull request
    that changes a manifest or lockfile; only a dated entry in `audit.toml`
    can allow an advisory.
- **Manual, before a release (D-119).** These jobs have no schedule. Run them
  with `gh workflow run <file>` before a release (`ai-rules/RELEASES.md`).
- **Manual (`formal.yml`):** the TLA+ nightly-bound models, the Apalache
  inductive checks with the wider roster, and the Verus proof set.
- **Manual (`assurance.yml`):** Miri `--all`, all Kani harnesses, 120
  seconds of fuzzing per target with a crash artifact, and the Loom model.
- **Manual (`mutants.yml`):** cargo-mutants 27.1.0 on `crates/swap-core/src`
  and the scheduler. The job fails on a survivor and uploads `mutants.out/`.
- **Manual (`endgame.yml`):** the full deterministic event matrix in
  `swap-sim`. The job runs sizes 2, 3, 5, 8, 12, 20, and 40, and uploads the
  JSON and Markdown reports. The pull-request job runs the same shapes at sizes
  2, 3, 5, and 8 through `crates/swap-sim/tests/matrix.rs`.
- **Release (`release.yml`):** a CI gate that refuses unless `ci.yml`
  succeeded on the exact tagged commit (MSW-191), the E2E gate, the Windows
  and Linux installers, attestations, and `SHA256SUMS`. A `workflow_dispatch`
  dry run prints the gate decision without publishing.

Not in CI yet: a secret scan, long random simulation seed
runs, the chaos and DST matrices, the restore drill, packaged smoke on clean
VMs, and a live test-guild run.

Not covered by the assurance sweep: the SQLite FFI and SQL statements (Miri
cannot execute foreign code), the Tokio scheduler and `Notify` wakeups (Loom
cannot run Tokio), the full `scrub_metadata` call graph in Kani (CBMC does not
bound the standard allocation), and the Discord HTTP and gateway shapes
(`swap-discord/tests/setup_http.rs` and the simulator cover them).

## Flake policy

No blind retries. A flaky test gets a seed, an issue, and a quarantine label;
it does not gate releases until fixed. Never weaken an assertion to hide a real
intermittency.

## Scenario traceability

Every scenario in `specs/features/` maps to a test or carries `@pending`
(D-038). The convention and the gate are in `ai-rules/GHERKIN.md`. A feature
file that cucumber-rs runs counts as mapped in full and needs no per-test
comment. When you add a test that proves a scenario, add the `// scenario:`
comment and remove the `@pending` tag in the same PR.

A new or changed scenario in the modeled scope also updates the formal
requirement model in `specs/requirements/model.py` and runs
`scripts/requirements-check.sh` (D-076). A contradiction, an unsatisfiable
scenario, a missing entailment, an unsatisfiable premise, a rule without a
necessity witness, or a coverage gap blocks the change. The modeled scope is
the fill-in, leave, handoff, and scheduling rules.

## DoD

A behaviour is done when its scenario exists, its test fails before the change
and passes after, the test declares the scenario with `// scenario:`, the
scenario has no `@pending` tag, `scripts/check.sh` is green, and the tracker has
evidence. A change to a requirement, setting, decision, or scenario in the
modeled scope also updates `specs/requirements/` and the requirement gate
passes.
