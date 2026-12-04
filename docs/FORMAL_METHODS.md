# Formal methods

Formal verification is a design tool for the event rules. It is not a product
dependency, a release artifact, or an architecture driver. The program starts
with decision D-037 (formal verification program v2). D-071 sets the
Rust-first verification pillar. D-076 adds the requirement consistency gate.
This file describes the current tools, the planned routes, and the gates.

## Goals

1. Find design bugs in claim, offer, custody, expiry, fill-in, leave and
   restore, schedule, delivery, reveal, and anonymity before they reach users.
2. Prevent invariant regressions when the modeled code changes.
3. Keep a precise, reviewable description of the rules for humans and agents.

## Tools

- **TLA+ 1.8.0 and TLC** for finite design models. The jar is not committed.
  `scripts/formal/check.sh` downloads it from our own release asset
  `tools-tla2tools-1.8.0` and checks a pinned SHA-256 (D-062). A mismatch
  fails the check.

  We mirror the jar because the upstream `v1.8.0` asset is mutable. Upstream
  rebuilt it on 2026-11-26 and again on 2026-11-28, and each rebuild broke
  the pin. The mirror holds the 2026-11-28 build (`sha256:df7cef5d…`). The
  script keeps the upstream URL as a provenance comment.

  To update the mirror:
  1. Download the new upstream `tla2tools.jar`.
  2. Compare its SHA-256 with the digest that the GitHub API reports for the
     upstream asset.
  3. Run `scripts/formal/check.sh` and `scripts/formal/check.sh nightly` with
     the new jar. Every model and every mutation must pass.
  4. Upload the jar to a new release tag `tools-tla2tools-<version>`. Do not
     replace the asset of an existing tag.
  5. Change `TLA_URL`, `TLA_SHA256`, and the provenance comment in
     `scripts/formal/check.sh` in one PR. The script replaces the cached
     `target/formal/tla2tools.jar` when the new hash does not match the pin.
     Change the cache key in `.github/workflows/formal.yml` in the same PR.
  6. Record the change in a tracker decision or in the issue evidence.
- **Apalache 0.63.0** checks inductive invariants for the claim and
  delivery models (MSW-108). `scripts/formal/apalache.sh` downloads the
  versioned upstream asset `apalache-0.63.0.tgz` and checks a pinned SHA-256
  (`a756e96a…`). A mismatch fails the check. The script caches the release
  in `target/apalache/`. Apalache needs Java 17 or later.
- **proptest-state-machine** for model-based tests against the real Rust types
  and engine.
- **Verus** is the code tier for pure Rust (D-071). The first proof is the
  flat planner checker in `crates/swap-plan-check/verus/flat_plan_check.rs`
  (MSW-133). The toolchain is pinned to Verus 0.2026.11.22.1ce6a59 and its
  bundled Z3 4.16.0. The crate is dev-only. The product build does not use
  Verus.
- **z3-solver 5.3.2.0** for the finite requirement consistency model (D-076).
  `specs/requirements/` formalizes the normative fill-in, leave, handoff, and
  scheduling rules. `scripts/requirements-check.sh` runs the checks. CI
  installs the pinned package from `specs/requirements/requirements.txt`.
- **Kani 0.68.0** proves bounded safety for small pure functions: the custom-ID
  segment predicate, `detect_kind`, the checked size arithmetic, the in-bounds
  range clear, the group sizes, and the cadence (MSW-135). Every harness has an
  explicit bound. Kani proves panic, overflow, and out-of-bounds safety inside
  that bound; it does not prove functional correctness at scale. The segment
  harness feeds 9 bytes against the 8-byte bound, so the length guard is
  observable; a unit test covers the product's 65-byte event rejection. The
  full String round-trip stays with the proptest and fuzz tests because CBMC
  does not bound the standard allocation. `scripts/kani.sh` is the runner;
  `scripts/kani.sh --mutations` breaks one guard per harness and requires a
  failed check (D-075).
- **Miri** (pinned nightly-2026-11-20) is the undefined-behaviour backstop for
  the pure and codec tests. The product has no unsafe code; the e2e bridge is
  the only unsafe block. Miri is the dependency and future-unsafe backstop. It
  does not run SQLite FFI, child processes, or the full schedule generator.
  `scripts/miri.sh` owns the bounded scope.
- **cargo-fuzz 0.13.2** fuzzes the module-header parser, the audio tag scrub,
  the zip intake, the custom-ID codec, and the DM link parser (D-120) with in-memory bytes. The targets read no file and open
  no socket. `scripts/fuzz.sh` builds on every matching pull request and runs
  for 120 seconds per target nightly.
- **Loom 0.7** checks every interleaving of the inbound queue registry. The
  product type compiles with `--cfg loom` and uses Loom's `Arc`, `Mutex`, and
  `AtomicBool` for the test, so the registry sharing is modeled too. Loom
  cannot run Tokio, `Notify`, or SQLite, so the durable outbox stays with
  `SwapDelivery.tla` and the DB tests. `scripts/loom.sh` is the runner.
- **ITF replay** spike: TLC can dump a JSON counterexample with `-dumpTrace
  json`. That JSON is not the ITF schema, and the pinned jar has no ITF
  converter. Use NDJSON trace validation for Tier 3 until a pinned converter
  is justified.

TLAPS, Lean, Creusot, Prusti, Dafny, Aeneas, and Rocq are not part of the
pillar (D-071, D-073). Verus is the code tier. A new tool needs a decision.

## Planned routes (D-037)

These routes are decided. They are not built yet. Each route has an issue.

- **Type-level anonymity (MSW-105).** Owner, title, comment, and contributor
  values are wrapped in `HostOnly<T>`. Only code that holds a `Revealed`
  capability can unwrap them. The capability exists only after the host
  triggers the reveal. Participant DTOs cannot hold a `HostOnly<T>`.
- **DB-enforced invariants (MSW-081).** SQLite constraints and triggers
  refuse a repeat pair, an own-track assignment, and a second active holder.
  The engine checks stay; the database is the last line.
- **Planner checker with certificates (MSW-107).** The planner is untrusted.
  A small checker verifies every plan against the hard invariants. When no
  plan exists, the planner returns a Hall infeasibility certificate: a set of
  tracks whose eligible participants are fewer than the tracks. The checker
  verifies the certificate.
  The flat checker is proved in MSW-133. MSW-107 adds the verified
  executable certificate verifier `check_flat_certificate` and the end-to-end
  theorem `theorem_accepted_certificate_is_infeasible`. The shipped
  certificate verifier is a port of it. `swap-engine::plan_check` runs the
  checker before the lock and refuses an invalid plan; an incomplete strict
  round gets a verified certificate with the blocking tracks and eligible
  people (`lockCheck` in the planner data). The remaining steps are the port
  of `check_plan` to the flat core and the UI text.
  **Finding (MSW-107):** the MSW-133 certificate contract was unsatisfiable.
  A bare `&&&` bullet binds below `==>`, so `cert_completeness` was a
  conjunction over all integers and was false. The counting theorem was
  vacuous. The fix puts the antecedent in braces. A vacuity probe in
  `verus/mutations.sh` must fail.

TLA+ trace validation (MSW-106) and the Apalache inductive invariants
(MSW-108) are implemented. See "Trace validation" and "Inductive invariants".

New protocol models stay on TLA+. Pure Rust functions use Verus.

## Friction and ownership

- The formal artifacts are dev-only. Product crates do not import them.
- Any model, harness, or skill can be deleted in one PR. Deleting the artifacts
  does not change product behavior or the schema.
- `scripts/formal/check.sh` is authoritative. The shared skill
  `ai-rules/skills/formal-verification/SKILL.md` is guidance. A stale skill or a missing agent must not disable the checks.
- Agents may fix mechanical drift. A change to a property, its meaning, or its
  bounds needs human approval through a tracker decision.
- Verification does not mandate a product refactor. If a proof needs an
  architectural change, write an ADR and decide it on product grounds.

## Target list

The models follow their features. Each model lands with the feature it
describes.

| Target | Model or tool | Issue | Status |
|---|---|---|---|
| Claim, offer, custody, expiry | `specs/tla/SwapClaim.tla` | — | implemented |
| Extended deadline still finishes the event | `specs/tla/SwapClaimFinish.tla` | MSW-212, MSW-213, MSW-243 | implemented |
| Fill-in chain and leave/restore | `specs/tla/SwapFillIn.tla` | MSW-131 | implemented |
| Assignment lifecycle | `crates/swap-core/tests/assignment_machine.rs` | — | implemented |
| Parser and custom-ID codec | `custom_id.rs` and `scrub.rs` property tests; Kani bounds; fuzz targets | MSW-135 | implemented |
| Delivery terminal safety | `specs/tla/SwapDelivery.tla`; Loom queue model | MSW-135 | implemented |
| Undefined behavior | Miri bounded set | MSW-135 | implemented |
| Hostile parser input | cargo-fuzz targets | MSW-135 | implemented |
| Requirement consistency | `specs/requirements/` (Z3) | MSW-137 | implemented |
| Anonymity projections | `swap-sim` outbound audit | — | partial |
| DB-enforced invariants | SQLite constraints and triggers | MSW-081 | planned |
| Type-level anonymity | `HostOnly<T>` + `Revealed` capability, with a `compile_fail` proof | MSW-105 | in place |
| Engine trace validation | NDJSON traces and a Python checker | MSW-106 | implemented: claim, schedule, reveal |
| Planner checker | `crates/swap-plan-check/verus/flat_plan_check.rs` | MSW-107, MSW-133 | checker and certificate verifier proved; product integration open |
| Inductive invariants | `SwapClaimInductive.tla`, `SwapDeliveryInductive.tla` (Apalache) | MSW-108 | implemented |
| Flow guidance: no dead end, every task announced | `specs/tla/SwapGuidance.tla` | MSW-176 | implemented (model and host copy catalog); decision-card UI checks open |
| Classic schedule | `specs/tla/SwapSchedule.tla` | MSW-037 | implemented |
| Queue | `specs/tla/SwapQueue.tla` | MSW-038 | implemented |
| Reveal gate | `specs/tla/SwapReveal.tla` | MSW-041 | implemented |
| Single-writer guard and fencing | `specs/tla/SwapWriter.tla` | — | implemented |
| Inbound DM recovery and outage deadlines | `specs/tla/SwapInbound.tla` | — | implemented |
| Restore check after a restore during an event | `specs/tla/SwapRestore.tla` | MSW-183 | implemented |
| Co-host roles and audited decisions | `specs/tla/SwapCoHost.tla` | MSW-117 | implemented |
| Rust mutation testing | `cargo-mutants` nightly | MSW-097 | planned |

## Gates

- `specs/tla/mapping.json` lists the Rust files and functions that each model
  covers. `scripts/formal/changed.mjs <base>` exits 0 when a diff touches a
  mapped file, `specs/tla/`, or `scripts/formal/`.
- `ci.yml` calls `.github/workflows/formal.yml` for every pull request, so the
  formal job is part of `ci-gate`. The job runs `scripts/formal/check.sh` only
  when `changed.mjs` reports a mapped change; a skipped job counts as success.
  The full run is manual before a release (D-119). `changed.mjs` uses `git diff
  --no-renames`, so a moved or renamed mapped file also runs the gate.
- `formal.yml` has a `trace-pr` job for a mapped change or a change in the
  trace scope. The scope is the `trace.covers` list in
  `specs/tla/mapping.json`. The job runs `cargo test -p swap-sim --test trace`
  and `scripts/trace-check.sh`. The compile takes about one minute. The replay
  takes about one second. A skipped job counts as success. The manual
  `tla-nightly` job runs the trace replay as the backstop for a direct push.
- The PR formal job runs only for `pull_request` events. A direct push to
  `main` does not run it; the manual job before a release is the backstop. Add a `push` trigger
  if the release gate must cover direct pushes.
- The `tla-pr` job also runs `scripts/formal/apalache.sh` after TLC, and
  `tla-nightly` runs `scripts/formal/apalache.sh nightly`. The PR run takes
  about 2 minutes. `scripts/check.sh` does not run Apalache, because the
  release is 190 MB; the CI job is the gate.
- `scripts/check.sh` runs `scripts/formal/check.sh` when `java` is on `PATH`.
  Otherwise it prints `formal: SKIPPED (no java)`.
- `ci.yml` calls `.github/workflows/assurance.yml` for every pull request, so
  the Miri, Kani, fuzz-build, and Loom jobs are part of `ci-gate`. Each job is
  path-filtered; a skipped job counts as success. The full run is manual
  before a release (D-119). The four checks are not in `scripts/check.sh` because the
  toolchains and the run time are out of scope for a local quick gate.
- The "Model" step in `ai-rules/WORKFLOW.md` applies to every change to a
  mapped file. A `full` ceremony issue records the formal evidence.
- `formal.yml` has a `verus-pr` job for changes under `crates/swap-plan-check/`
  or `formal.yml`, and a `verus-nightly` job for the full set. The job installs
  the pinned Verus zip by SHA-256, runs `verus --no-cheating --triggers-mode silent --time`, the
  conformance comparison, and the two mutation sets. It has no fixed time cap
  (D-074). The observed proof time is about one second.
- The Verus trust boundary is Verus, its bundled Z3, rustc, and vstd. The Rust
  round checker and the flattening adapter are not verified. The conformance
  corpus covers the adapter. The executable certificate verifier is not
  verified.
- `scripts/check.sh` does not run Verus because the toolchain is not a product
  dependency. The CI job is the gate. A local run uses the pinned toolchain
  under `/tmp/opencode/verus`.

## Requirement consistency

D-076 adds a solver-backed consistency gate for the normative requirements.
The model is in `specs/requirements/`. It is a reviewed formalization, not a
second source of truth. The natural-language source wins. A stale model is a
defect.

The gate checks eight properties:

1. The conjunction of all must rules is satisfiable.
2. No pair of rules has an unsatisfiable conjunction.
3. Every formalized scenario has a witness: `rules and pre and action and post`
   is satisfiable.
4. Every formalized scenario entails its postcondition:
   `rules and pre and action and not post` is unsatisfiable.
5. Every reachable premise is satisfiable with all must rules.
6. Every rule is necessary: remove it, and at least one linked scenario no
   longer entails its postcondition.
7. Every rule links at least one scenario, and every scenario links at least
   one rule.
8. No solver query returns `unknown` or times out. The gate fails closed.

A failure reports the rule ids, the source links, the premise, and the unsat
core. The report is `docs/generated/REQUIREMENT_CONSISTENCY.md`. It lists the
rule table, the scenario results, the premises, the contradiction pairs, the
unsat cores, the rule necessity, the coverage gaps, the known-bad results, and
the solver version.

The pilot has 23 formalized scenarios from 22 source scenarios. The other
scenarios are outside the modeled scope. Six of the 23 formalized scenarios
are `@pending`. PASS means model satisfiability and entailment, not
implementation.

The domain is finite and explicit: 3 participants, 3 tracks, 3 rounds, 6
turns, and 2 restore invitations. The model uses integer hours; wall-clock
time and DST stay outside the model. Defaults are separate from the current
event settings. A host-set 12-hour regular claim window is allowed.

The replan opt-in in REQ-JOIN-006 is a documented exception. The rule
`R-RESTORE-FILLIN-ONLY` applies only when `replan_allowed` is false. The tests
show that the opt-in can give a personal track.

### Known-bad corpus, mutation, and negative tests

`specs/requirements/tests/known_bad.py` reproduces the three contradictions
from the 2026-11-28 reviews:

- a 12-hour fill-in claim window and a 6-hour window (D-014, D-069);
- a global 3-offer cap and an unlimited host list (D-014, D-070);
- a shared handoff budget and an extra tier-2 turn outside the budget
  (D-014, D-050).

Each case has a separate premise. The gate must detect each case and name both
sources. The tests include:

- a tier-1 offer to a removed participant is unsatisfiable;
- a tier-2 offer with no submitted own turn is unsatisfiable;
- a tier-2 offer with no plan gap is unsatisfiable;
- a mock solver `unknown` fails the gate;
- a premise-dependent contradiction is unsatisfiable;
- a host-set 12-hour regular claim window is satisfiable;
- the replan opt-in is satisfiable;
- the restore boundary is exclusive at 168 hours;
- deleting `R-NO-REPEAT` or mutating the fill-in claim window fails the gate;
- a rule removal leaves a coverage gap;
- the link manifest detects a partial link removal.

### Trusted gap

The model is a finite formalization. A wrong or incomplete model can miss a
contradiction in the natural-language source. The source links and the review
of the model are mandatory. Entailment is relative to the model: a weak
postcondition can pass. The necessity check catches a rule that no linked
scenario exercises. The pair check covers two rules at a time; the base
conjunction check covers all must rules together and is the authoritative
global check. The model does not prove the product code, the SQLite schema,
Discord delivery, or wall-clock time. It does not replace the TLA+ protocol
models or the tests.

## Code-tier assurance

The assurance sweep is the code tier for tools that check the shipped Rust
without a model. The gate is `.github/workflows/assurance.yml`. It is called by
`ci.yml`, so its jobs are part of `ci-gate`. Each job is path-filtered on a pull
request; a skipped job counts as success. The full run is manual before a
release (D-119).

| Check | Scope | Bound | Time |
|---|---|---|---|
| Miri `--all` | `swap-core` ledger, state, reveal, queue, groups, one full schedule; the `swap-db` string codec; `swap-discord` custom IDs; `swap-files` scrub and policy | fixed cases and the ledger, reveal, queue, and scrub proptests; 4 proptest cases | about 3 min 30 s warm (93 tests) |
| Kani | eight harnesses in `swap-core`, `swap-files`, and `swap-discord` | 9-byte input against an 8-byte segment bound, 32-byte prefix, 64-person roster, 10,000 rounds, 16-byte slice, one 4-byte MPEG or syncsafe header | about 5 min |
| cargo-fuzz | module header, audio tags, zip intake, custom ID, DM link parse | 60 s per target locally, 120 s nightly | 3 min 4 s for 60 s per target |
| Loom | `QueueRegistry` registration, stop, and drain | 2 threads | about 1 min cold, under 1 s warm |

The trust boundaries are:

- Miri, the pinned nightly, and the standard library. Miri runs with
  `-Zmiri-disable-isolation` because proptest reads the current directory. A
  pass covers only the tests in the script.
- Kani 0.68.0, CBMC 6.11.0, the pinned toolchain, and the harness bounds. A
  pass says nothing about inputs outside the bound.
- libFuzzer, the seed corpus, and the in-memory target. A pass is not a proof;
  it is a search with a time budget.
- Loom and the `--cfg loom` build of `QueueRegistry`. A pass covers the queue
  registry only.

Each check has a known-bad input that fails and is not committed. The rule is
D-075: a proof stays only when a deliberately broken variant fails.
`scripts/kani.sh --mutations` records the eight Kani variants: segment length,
`detect_kind` bounds, checked-add overflow, the zero range bound, the MPEG
free-format guard, the syncsafe high-bit guard, group-size overflow, and the
cadence floor. The Loom, Miri, and fuzz known-bad runs are
recorded in the MSW-135 evidence.

The Miri scope deliberately leaves out:

- SQLite through `rusqlite` (foreign code is not executable under Miri);
- `openmpt123` renders and every test that spawns a process;
- the generated schedule set and the model-based state machine (they are too
  slow under the interpreter).

The Kani scope deliberately leaves out the full `scrub_metadata` call graph.
CBMC does not bound the standard allocation and the byte loops; the fuzzer and
the proptest cover that path instead.

## Invariants

The claim model checks:

- `NoRepeat`: a seen pair is never offered again.
- `NoOwnTrack`: a participant never holds the track they seeded.
- `NoOwnOffer`: a participant is never offered the track they seeded.
- `AtMostOneActivePerPerson`: a participant has at most one open offer or held track.
- `AtMostOneOfferPerTrack`: a track has at most one open offer.
- `AtMostOneOfferPerPerson`: a participant has at most one open offer.
- `NoExpiredReoffer`: an expired pair is never offered again.
- `NoAutoSkipWithoutOptIn`: only the host's opt-in lets the auto-skip resolve a
  turn.
- `EveryLateFileMarked`: every late file is marked in `late`, including a host
  add.
- `NoAutoSkipWhilePaused`: a pause also freezes the auto-skip (D-126).
- `TypeOK`: every variable has the expected shape.

Claim windows use a bounded logical clock. Real time, DST, reminders, SQLite,
Discord, files, and the UI are outside the model.

The delivery model checks:

- `SentWereEnqueued`: a sent effect was enqueued first.
- `AckedWereSent`: an acknowledgement refers to a sent effect.
- `AckedWereEnqueued`: an acknowledgement refers to an enqueued effect.
- `NoLostEffect`: every enqueued effect is pending, acknowledged, or failed.
- `FailedWereEnqueued`: a failed effect was enqueued first.
- `FailedWereAlerted`: every failed effect committed a host-visible audit row.
- `TerminalExclusive`: an effect is not both acknowledged and failed.
- `UniqueKeys`: dedupe keys are unique.
- `AttemptsBounded`: the attempt counter stays within the bound.
- `NoDuplicateDelivery`: Discord stores each effect at most once.
- `TypeOK`: every variable has the expected shape.
- `EventuallyTerminal`: under weak fairness, every enqueued effect becomes
  acknowledged or failed. This is a liveness property; the configs use
  `SPECIFICATION Spec`, so TLC checks it.

Every send carries the row nonce, and Discord stores a repeated nonce once.
`Crash` loses the in-flight responses but keeps the SQLite rows; `Restart`
brings the worker back. The number of crashes is bounded. The model proves
safety across lost responses, crashes, and the retry budget. The retry budget
stands for the retry limit: 24 hours and at least 12 failed attempts. The
backoff delay and wall-clock time are outside the model. The model assumes that the Discord nonce window covers the
gap between two sends of one row.

The schedule model checks:

- `CompleteRounds`: R1 covers every track with its owner. Every planned
  exchange round gives one track to each participant and one participant to
  each track.
- `NoRepeat`: no participant-track pair appears in two exchange rounds.
- `NoOwnTrack`: no exchange round gives a participant the track they seeded.
- `GroupContainment`: a participant receives a track from the group one phase
  step forward. A fallback phase can use the global pool.
- `SealedPlanComplete`: a locked plan has every exchange round.
- `TypeOK`: every variable has the expected shape.

The schedule model assumes strict participation. Flexible handoff caps, away
ranges, fill-ins, bench states, and manual edits are outside the checked bound.
`Seal` models the plan lock only. It does not model the `start_event`
preconditions: the closed seed round, departed participants and explicit gaps,
or commitment verification. Those gates are outside the checked bound.
The group bounds keep the group sizes equal because the classic group planner
requires one track per participant per group.

The reveal model checks:

- `NoRevealBeforeHostAction`: the reveal is not published before the one-shot
  host command.
- `NoRevealWithActiveAssignments`: the reveal is not published while an
  assignment is active.
- `NoBlockedPressPublishes`: a publish requires a host press whose eligibility
  snapshot was true. A blocked press is rejected and consumed.
- `NoIdentityBeforeReveal`: before the gate, the participant projection has no
  seed owner, title, or comment fact in any mode. It has no editor assignment
  fact in hidden mode. An open schedule can show the editor assignment (D-045).
- `StreamSafeDefault`: stream-safe is on at Init. While it is on, the presenter
  has no identity or assignment fact. It turns off only after host
  confirmation, before or after publish.
- `PublishedImpliesPlanComplete`: in rounds mode, a reveal is published only
  after the plan is complete.
- `PublishedImpliesQueueDone`: in queue mode, a reveal is published only after
  every turn is resolved and the queue is stopped or finished (D-124, D-125).
- `PublishedImpliesCommitmentVerified`: a reveal is published only after the
  commitment is verified.
- `SettledWasWorked`: a settled track had at least one turn resolved.
- `SettledIsFinal`: a settled track is never claimed again.
- `TypeOK`: every variable has the expected shape.

The reveal model abstracts the participant projection to four fact kinds:
seed owner, title, comments, and editor assignment. It excludes the seed owner
from editor assignment facts. It does not model opaque assignment text, the
Discord message split, redaction, or the ZIP export.
Atomic publish is structural: one action sets the state and the projection.
The model does not recompute the commitment hash.

The open schedule shows editor assignment facts before the reveal (D-045). It
never shows seed owners, titles, or comments. **Known code gap (MSW-120):** the
current engine `participant_schedule` and the Discord `handle_schedule` still
send owner names, titles, and comments in open mode. The model forbids that
leak. Do not treat the current open-schedule response as a legal behaviour.
`mapping.json` lists both projection functions, so a fix to MSW-120 runs the
reveal gate.

The stream-safe switch is a UI control (`ui/src/views/Reveal.tsx` and
`ui/src/App.tsx`). It is not listed in `mapping.json`, so a UI-only presenter
change does not trigger the formal gate. The model checks the protocol, not the
rendering.

The host command is a one-shot token. `HostPress` snapshots whether the
assignment set, plan, and commitment allow a publish. `Publish` requires that
snapshot. `Reject` consumes the token and the snapshot when the press is
blocked; a later publish requires a new host call. The audit row is written
only after a successful publish.

The fill-in model checks:

- `NoRepeat`: a seen pair is never offered again.
- `NoExpiredReoffer`: under the default `ReofferAfterExpiry::Never`, an
  expired fill-in pair is never offered again. The other policies are outside
  the bound.
- `NoOwnTrack`: a participant is never offered the track they seeded.
- `Tier1BeforeTier2`: the first chain offer is tier 1 whenever a tier-1 person
  is eligible at that moment.
- `Tier2OnlyNoTier1`: a tier-2 offer is made only when no tier-1 person is
  eligible. The `tier1_open` fact records the eligibility check at offer time
  for the auto, host-list, and host-appoint flows.
- `OneExtraPerRound`: a person never takes two tier-2 turns in one round. An
  offered tier-2 turn is not for a pair that already took an extra turn.
- `ExtraTurnOutsideBudget`: the handoff budget counts planned and tier-1 turns
  only.
- `ClaimBeforeEdit`: a claim is inside the claim window. A planned claim keeps
  the round deadline. A chain or host-list claim starts the edit window. A host
  appointment keeps the host-set due time.
- `SubmitBeforeDue`: a submitted turn ends no later than its edit due time.
- `RestoreExpiry`: a restore confirm or decline is inside the invitation
  window, and an expiry is after it.
- `NoFutureAfterLeave`: no active offer points at a leaver, and a restored
  person starts in a later round.
- `NoAutoAdvance`: only a host action opens a round.
- `AutoChainFromStranded`: an auto-chain starts only from a stranded
  assignment. A gap has no assignment row and can only be host-listed or
  host-appointed.
- `HostListScanned`: an exhausted host list offered or marked every entry that
  is not eligible now. A tier-2 entry can stay untried while a tier-1 person is
  eligible.
- `ChainBudget`: an auto-chain makes at most three offers, a host list at most
  one offer per entry, and an exhausted chain opens a host decision only from a
  stranded assignment.
- `TypeOK`: every variable has the expected shape.

The model keeps one live planned offer per exchange round and at most one
active fill-in offer. It keeps terminal planned and fill records, so the
submitted and skipped branches of `NoRepeat` and `ClaimBeforeEdit` are
reachable. It keeps one outstanding restore invitation, not a queue. A gap is
a planned cell with no offer: the plan gives it to no one, the planned person
left before the round opened, or the pair is already seen. An auto-chain starts
only from a stranded assignment, because `on_slot_stranded` is the only entry
point. A claimed fill skip or a leave restarts the chain from the stranded
record; an offered skip continues the current chain. A host list can take over
an auto chain.

The code has three windows. A planned turn uses the round deadline for the
claim and the edit due time. A chain or host-list offer uses a separate claim
window, and its edit window starts at the claim. A host appointment uses the
host-set due time for the claim and the edit due time, and a claim keeps it.
The tier PR model uses positive values: `RoundWindow = 1`, `FillInClaimWindow = 1`,
`FillInEditWindow = 1`, and `HostDue = 2` ticks. The leave model scales the
windows to zero to keep time progression small. The nightly model uses
`1, 1, 2, 2` ticks and `RestoreWindow = 2`. `RestoreWindow` is the scaled form
of the engine's seven-day `RESTORE_REQUEST_SECS` constant. A tick is a logical
unit, not a second.

The plan can give one person several turns in the first exchange round. The
model tracks one live planned offer and records an earlier completed planned
turn as `InitialSeen` and `InitialFinished`. That turn is seen, counts toward
the handoff budget, and resolves its track. The model does not track the other
planned offers in that round.

Abstractions not modeled: the per-person handoff cap and readiness (the model
uses one `HandoffCap` and treats every participant as ready); flow selection
from settings (the auto, host-list, and host-appoint flows interleave); ranking
by the Step in opt-in (D-123), fewest expired offers, fewest edits, and a
stable hash (any eligible person can be chosen, so the opt-in changes no
modeled property); the
tier-1 role and owner relation beyond the offered track; and the full
`CanPlan` preconditions (readiness, plan generation, and seen-ledger upgrades).
`RoundWindow` stands for both the round window and the final-round window. The
model keeps one chain at a time; the engine can have one active chain per slot.
The host due time is a fixed `HostDue` value; the engine defaults to the later
of the round deadline and the fill-in window from now and accepts a host-set due
up to 14 days. The model submits only from a claimed record; the engine can
resubmit a submitted turn (latest version wins) and has an overdue state. The
expiry re-offer rule is outside this model; `SwapQueue.tla` checks the D-118
last-resort rule.
The model also abstracts quiet hours, Discord, SQLite, files, delivery, the
participant projection, and real time. It does not model plan generation, the
seed round, deadline extension, schedule-review voiding, or delivery
cancellation on leave. It checks safety, not liveness or trace conformance
(MSW-106).

The queue model checks:

- `NoRepeat`: a seen pair is never offered again. A claim and a skip after a
  claim are seen. A pre-claim skip is not.
- `NoOwnOffer`: the queue never offers the seed owner their own track. Classic
  custody (`NoOwnTrack`) is outside this model.
- `AtMostOneOfferPerTrack`: a track has at most one open offer, including
  across waves.
- `AtMostOneOfferPerPerson`: a participant has at most one open offer.
- `AtMostOneActivePerPerson`: a participant has at most one open offer or
  claimed track.
- `AtMostOneClaimPerTrack`: a track has at most one claimant.
- `ClaimsWithinCap`: a participant sees at most the per-participant claim
  target. `dispatch_queue_wave` skips a participant at the claim cap (MSW-153).
- `ReadyGate`: an offer is created only for a Ready participant. A later pause
  does not close an existing offer.
- `EligibilityGate`: an offer goes only to an Active Participant. A left
  participant and a fill-in are not eligible.
- `NoPausedWave`: a wave creates offers only while the event is Active.
- `ClaimWithinWindow`: a claim occurs no later than the claim deadline. A
  paused event judges the claim at the pause start.
- `LastResortOnlyNeeded`: an expired pair returns only when no other eligible
  person can take the track at the moment of the offer (D-118).
- `NoExpiryPause`: an expiry never pauses the person or starts a cooldown.
- `DecisionHoldsTrack`: an open host decision holds the track.
- `NoSilentMove`: without the auto-skip opt-in, a deadline never moves a
  track.
- `NoReplaceAfterMove`: a newer file never replaces the next holder's file.
- `NoExpiryWhilePaused`, `NoDecisionWhilePaused`, `NoAutoSkipWhilePaused`: a
  pause freezes the clock, so no offer expires, no host decision opens, and the
  auto-skip does not run while the event is paused.
- `AutoSkipAfterGrace`: the auto-skip waits for the host's grace after the
  deadline.
- `TypeOK`: every variable has the expected shape.

The model uses finite participant and track sets. It does not prove a property
for an unbounded roster. It does not model the edit deadline or the overdue
state, the final or retired track states, the host deadline decisions, or the
leave transition; a left participant is a constant. The claim window and the
auto-skip grace are symbolic ticks, not wall-clock durations.

The model counts a claim and a skip after a claim toward the claim target, as
the engine does: `claims_by_person` counts the seen pairs for the dispatch cap
and for `queue_coverage`. `OtherCanTake` follows the engine's base candidate
rule, which excludes a person at the claim target. The queue model uses a bounded logical clock. `ReadyGate`,
`NoPausedWave`, and `LastResortOnlyNeeded` use a boolean history flag that
records a gate violation at the moment an offer is created. The flags keep the
model finite and let the mutation set test the guard directly.

The single-writer model (`SwapWriter.tla`) checks:

- `SingleWriterSends`: every send uses the current lease epoch, and one epoch
  belongs to one machine.
- `NoSendWithoutLease`: every send comes from the lease holder.
- `NoPreemptWhileFresh`: only a takeover moves the lease away from a machine
  with a fresh heartbeat. A start refuses a fresh foreign lease.
- `ViewsBelowLease`: no running bot holds an epoch newer than the lease.
- `TypeOK`: every variable has the expected shape.

The actions are `Start`, `Heartbeat`, `LoseLease`, `Expire` (the clock),
`Takeover`, `Send`, and `Crash`. `Crash` also stands for a failed heartbeat
write, because the app then stops the bot. One shared lease stands for the
backup-folder lock and the Discord lease message. The model fences each send
against the shared lease. The code reads the database copy, the folder copy,
and the last Discord lease that the app read. Without a backup folder, the app
reads the Discord lease at each heartbeat (60 seconds), not before each send.
In that case two computers can send for at most one heartbeat after a
takeover. The model does not cover that window, the two-start race on the
Discord message, or the OS lock between two processes on one computer.
`NoPreemptWhileFresh` uses a boolean history flag, as the queue gates do.

The guidance model (`SwapGuidance.tla`, MSW-176) checks:

- `TaskAnnounced`: when the state expects a task from a participant, the
  last message to that participant names the task.
- `NoDeadEnd`: that message offers an action that resolves the task, and the
  engine accepts the action in the current state.
- `HostTaskAnnounced`: every open host decision sent a host alert, and the
  mission-control next-action card names the expected host task.
- `HostNoDeadEnd`: every decision card and the next-action card offer an
  action that resolves the task, and the engine accepts the action.
- `TypeOK`: every variable has the expected shape.

`Catalog` in the model is the participant copy catalog: for each message, the
task, the actions, a literal part of the real text (`says`), the source file,
and the delivery variant. `HostViews` holds the mission-control lines and
next actions. `scripts/tests/guidance-catalog.test.mjs` fails when the model
and the code differ: a missing text, other buttons in the production
`deliver` arm, a file reply that the text does not ask for, a text that
names a slash command (D-086), or a host text with "Nothing needs you" for an
expected task. The deadline prompt carries the extension buttons
(`PromptAction::Extend`: 1, 6, and 12 more hours) and Leave. A change to these files runs the
formal gate. The model covers the classic flow only. The queue, pause
and resume, reminders, groups, the outbox, and the message text are outside
the model. A stale button on an old message is outside the model. Five
reachability witnesses (`Never...`) must be violated, so the guarded states
are reachable.

The test-only `effects::dispatch` path sends the offer with the production
`offer_buttons` (Claim, Skip, Leave). The model follows the production
`deliver` path.

## Inductive invariants

`scripts/formal/apalache.sh` (MSW-108) checks with Apalache that the claim
and delivery invariant sets are inductive:

1. `Init => IndInv` (length 0);
2. `IndInv /\ Next => IndInv'` from every state that satisfies `IndInv`
   (length 1, the invariant checked only in the successor);
3. `IndInit` has a state (a violation of `FALSE` is required).

`IndInit` generates every state that satisfies `IndInv`. The clock, the
claim window, the due times, the attempt budget, and the crash budget are
unbounded integers. The roster is every subset of a small universe: 3 names
for the claim model on a pull request and 4 names nightly, and 4 effect names
for the delivery model. So the result does not depend on the TLC tick or
attempt bounds. It is not a proof for an unbounded roster.

The claim invariant set is inductive without a lemma. The delivery set needs
two lemmas: `InflightWasSent` and `PendingNotTerminal`. A mutation drops each
lemma and requires the consecution query to fail. Each other mutation breaks
one guard and requires the named invariant to fail. The set has 14 mutations.

## Model-checking bounds

| Run | Model | Bound | Time budget |
|---|---|---|---|
| Claim PR | 2 participants × 2 tracks | 3 ticks | 5 minutes |
| Claim nightly | 3 participants × 3 tracks | 2 ticks | 20 minutes |
| Delivery PR | 3 effects | 2 attempts, 1 crash | 5 minutes |
| Delivery nightly | 4 effects | 3 attempts, 2 crashes | 20 minutes |
| Schedule PR | 4 participants × 4 tracks | 3 exchange rounds | 5 minutes |
| Schedule grouped PR | 4 participants × 4 tracks | 2 groups, 2 exchange rounds | 5 minutes |
| Schedule nightly | 6 participants × 6 tracks | 4 exchange rounds, 2 groups | 20 minutes |
| Reveal PR | 2 participants × 2 tracks | 1 publish gate, hidden schedule | 5 minutes |
| Reveal nightly | 3 participants × 3 tracks | 1 publish gate, open schedule | 20 minutes |
| Fill-in PR (tiers) | 3 participants × 3 tracks × 1 round | no tick, positive claim/edit/host windows | 5 minutes |
| Fill-in leave PR | 2 participants × 2 tracks × 2 rounds | 1 tick, zero windows | 5 minutes |
| Fill-in nightly | 2 participants × 2 tracks × 2 rounds | 3 ticks, positive windows, restore window 2 | 20 minutes |
| Fill-in mutation | 3 participants × 3 tracks × 1 round | positive windows, no tick | 5 minutes |
| Fill-in leave mutation | 2 participants × 2 tracks × 2 rounds | 1 tick, zero windows | 5 minutes |
| Fill-in owner mutation | 1 participant × 1 own track | no tick | 5 minutes |
| Queue PR | 2 participants × 2 tracks | 3 ticks, one claim per participant | 5 minutes |
| Queue nightly | 3 participants × 2 tracks | 6 ticks, one claim per participant | 20 minutes |
| Queue mutation | 4 participants × 4 tracks | 5 ticks, two claims per participant | 5 minutes |
| Writer PR and mutation | 2 machines | epoch 4, 4 ticks, stale after 2 | 5 minutes |
| Writer nightly | 3 machines | epoch 5, 5 ticks, stale after 2 | 20 minutes |
| Inbound PR | 2 messages, 1 deadline | 3 ticks, 1 crash, 1 disconnect, liveness | 5 minutes |
| Inbound nightly | 3 messages, 1 deadline | 4 ticks, 1 crash, 2 disconnects, liveness | 20 minutes |
| Inbound mutation | 2 messages, 1 deadline | 3 ticks, 1 crash, 1 disconnect | 5 minutes |
| Guidance PR and mutation | 2 people × 2 rounds | no clock | 5 minutes |
| Guidance nightly | 3 people × 2 rounds | no clock | 20 minutes |
| Apalache claim PR | any roster in 3 names | unbounded clock | 5 minutes |
| Apalache claim nightly | any roster in 4 names | unbounded clock | 20 minutes |
| Apalache delivery | any effect set in 4 names | unbounded attempts and crashes | 5 minutes |

The claim PR model has 750 distinct states and the nightly model has 2,338,158.
The writer PR model has 7,241 distinct states and the nightly model has
185,046; both finish in a few seconds at 4 workers.
The delivery PR model has 1,801 distinct states and the nightly model has
75,330.
The schedule PR model has 82 distinct states and the grouped PR model has 10.
The schedule nightly model has 1,445 and finishes in 2 seconds.
The reveal PR model has 867 distinct states and the nightly model has 27,651;
both finish in about one second.
All fill-in and queue times below use `TLA_WORKERS=4`, which matches the
4-core CI runner. The tier PR model has 659,434 distinct states and finishes in
34 to 48 seconds. The leave PR model has 1,017,285 distinct states and finishes
in 45 to 58 seconds. The nightly model has 11,727,663 distinct states and
finishes in 8 minutes 28 seconds to 10 minutes 31 seconds. The queue PR model
has 87,712 distinct states (539,685 generated) and finishes in about two
seconds. The queue nightly model has 3,413,280 distinct states (22,996,901
generated) and finishes in 1 minute 4 seconds. The 29 fill-in mutations and the
16 queue mutations finish in about 1 minute 20 seconds together. The full PR
gate, including every model and all 167 mutations, finishes in 3 minutes 48
seconds at 4 workers. The full nightly gate finishes in 15 minutes 4 seconds
at 4 workers, under the 30-minute CI job timeout.
The guidance PR model has 34,874 distinct states and finishes in about 4
seconds. The guidance nightly model has 3 people and 2 rounds. A 3-round
nightly bound had 8,007,926 distinct states and took 5 minutes 17 seconds at
4 workers on a loaded machine, so the nightly bound uses 2 rounds.
The Apalache PR run took 1 minute 40 seconds and the nightly run 3 minutes
24 seconds with 4 parallel queries on a loaded machine (load average 77).
The inbound PR model has 28,484 distinct states and finishes in about one
second. The inbound nightly model has 640,055 distinct states and finishes in
about 21 seconds at 4 workers.
The nightly timeout is a hard ceiling. If a model exceeds its budget, reduce the
scope or use Apalache. A skipped model must be reported, never silently
ignored.

## Mutation rule

A property is not covered until a deliberately broken variant makes it fail.
`scripts/formal/check.sh` replaces one guard or update at a time and requires
TLC to report the named invariant. The set covers `TypeOK`, `NoRepeat`,
`NoOwnTrack`, `NoOwnOffer`, `AtMostOneOfferPerTrack`,
`AtMostOneOfferPerPerson`, `AtMostOneActivePerPerson`, and
`NoExpiredReoffer`, plus `AckedWereSent`, `SentWereEnqueued`, `UniqueKeys`,
`NoLostEffect` (an ack that drops the effect and a crash that drops in-flight
rows), `FailedWereAlerted`, `AttemptsBounded`, `NoDuplicateDelivery`, and the
delivery `TypeOK`. For the liveness property `EventuallyTerminal`, the script
removes the fairness condition and requires TLC to report that temporal
property (`MUTATION_KIND=PROPERTY`). A parse error or an unrelated failure is
not counted as a detected mutation.

The writer set removes the fencing check in `Send` (`SingleWriterSends`),
lets `Start` accept a fresh foreign lease (`NoPreemptWhileFresh`), and keeps
the epoch in `Takeover` (`SingleWriterSends`).

`scripts/formal/check.sh` applies the same rule to the schedule and reveal
models. The schedule set breaks `TypeOK`, `CompleteRounds` (the seed round and
the exchange matching), `NoRepeat`, `NoOwnTrack`, `GroupContainment`, and
`SealedPlanComplete`. The reveal set breaks `TypeOK`,
`NoRevealBeforeHostAction`, `NoRevealWithActiveAssignments`,
`NoIdentityBeforeReveal` (a hidden-mode assignment leak, open-mode owner,
title, and comment leaks, and a seed owner as an open assignment),
`StreamSafeDefault` (default off, an unconfirmed disable, and a full presenter),
`NoBlockedPressPublishes`, `PublishedImpliesPlanComplete`,
`PublishedImpliesQueueDone`, `SettledWasWorked` (a track settles without work),
`SettledIsFinal` (a settled track is claimed again), and
`PublishedImpliesCommitmentVerified`.

The fill-in set has 29 distinct mutations and breaks `TypeOK`, `NoRepeat`
(fill and planned), `NoExpiredReoffer`, `NoOwnTrack` (fill and planned),
`Tier1BeforeTier2`, `Tier2OnlyNoTier1` (auto, host-list, and host-appoint),
`OneExtraPerRound`, `ExtraTurnOutsideBudget`, `ClaimBeforeEdit` (fill due,
host due, and planned claim window), `SubmitBeforeDue` (planned and fill),
`RestoreExpiry` (accept, decline, and boundary), `NoFutureAfterLeave` (planned
leave, restored round, and fill leaver), `NoAutoAdvance`,
`AutoChainFromStranded`, `HostListScanned`, and `ChainBudget` (auto budget,
host-list budget, and gap decision). The earlier count of 12 entries was 11
distinct mutations: two entries replaced the same auto-chain tier guard. Each
temporary config checks only the named invariant, because state exploration
order varies with the worker count. A mutation that trips several properties
still counts for the intended one.

The queue set breaks `TypeOK`, `ReadyGate`, `ClaimWithinWindow`,
`NoPausedWave`, `ClaimsWithinCap`, `AtMostOneOfferPerPerson`,
`AtMostOneActivePerPerson`, `AtMostOneOfferPerTrack`,
`AtMostOneClaimPerTrack`, `NoRepeat`, `EligibilityGate`,
`LastResortOnlyNeeded`, `NoOwnOffer`, `NoExpiryPause`, `NoSilentMove`,
`DecisionHoldsTrack`, `NoReplaceAfterMove`, `NoExpiryWhilePaused`,
`NoDecisionWhilePaused`, `NoAutoSkipWhilePaused`, and `AutoSkipAfterGrace`.
The model has no policy set: D-117/D-118 fix the expiry rule to a last-resort
re-offer with no cooldown.

The inbound set breaks `CursorSafe` (the backfill moves the cursor before it
processes the message), `OnTimeAccepted` (lateness uses the processing time),
`NoPenaltyForOutage` (the tick expires before the backfill, and the tick
ignores the outage hold), `DeadlineOnlyByHost` (an outage moves the deadline
without the host), and `ExactlyOnce` (a second read processes the message
again). One temporal mutation removes the backfill gate on a reconnect. TLC
must then report that `NoLostMessage` is violated. The temporary config for a
temporal mutation keeps `SPECIFICATION Spec` and checks only the named
property. The guidance set breaks `TypeOK`, `TaskAnnounced` (a claim without
the track file), `NoDeadEnd` (the deadline prompt, the offer, the restore DM,
the track-file caption, and the extension DM without a resolving action),
`HostTaskAnnounced` (a deadline decision without a host alert, no reveal
step, and the old "Nothing needs you. R03 is ready when you are." line), and
`HostNoDeadEnd` (a fill-in card without Pass, and a reveal card without the
channel step). The TLC gate detects 167 mutations in total (counted from the
2026-12-04 run). The Apalache gate detects 14 more.

## Proof obligations (MSW-134)

- A new pure function that carries a `must` invariant from the PRD, a
  decision, or `ai-rules/DOMAIN.md` needs a proof, a model, or a recorded
  reason in the PR. A proof is a Verus contract or a Kani harness. A model is
  a TLA+ model in `specs/tla/mapping.json`.
- `specs/verification/map.json` lists every proof artifact that is not a TLC
  model: the tool, the property, the requirement or issue, the gate command,
  the CI job, and the mutation command. `scripts/tests/verification-map.test.mjs`
  fails when a Verus file or an Apalache module is not in the map.
- Mutation rule (D-075): a proof stays only when a deliberately broken
  variant fails. A vacuity probe or a reachability witness keeps each
  contract satisfiable.
- Delete rule: a proof, a model, or its map entry can go in one PR. The
  product build does not depend on it. Record the reason in the PR.
- CI: a changed proof runs on the pull request (`tla-pr`, `verus-pr`,
  `assurance.yml`). The full set runs nightly. Verus has no fixed time cap
  (D-074).
- The formal artifacts stay dev-only unless a decision promotes one into the
  product build.

## Coverage matrix

The matrix lists each hard risk and the strongest evidence for it. Proved
means a machine proof for every input inside the stated domain. Modelled means
an exhaustive TLC check inside the bounds. Tested means example, property, or
simulation tests.

| Risk | Proved | Modelled | Tested | Unproved gap |
|---|---|---|---|---|
| Repeat pair or own track in a claim | Apalache: claim set inductive (roster in 3 or 4 names) | `SwapClaim`, `SwapQueue`, `SwapFillIn` | `assignment_machine`, `swap-sim`, DB tests | unbounded roster; the DB constraints (MSW-081) |
| Repeat pair or own track in a plan | Verus: `check_flat_plan` | `SwapSchedule` | proptest, conformance corpus | the shipped Rust checker is not refined from the proof |
| Infeasible plan without an explanation | Verus: `check_flat_certificate` and the counting theorem; Rust port in the lock check | — | certificate corpus (600), lock-check tests | no UI text; the port is reviewed, not compiled from the proof |
| Duplicate or lost delivery | Apalache: delivery set inductive | `SwapDelivery` (liveness too) | outbox tests | the Discord nonce window; a live smoke test (MSW-044) |
| Two writers send | — | `SwapWriter` | writer tests | the one-heartbeat window without a backup folder |
| Lost inbound message, penalty for an outage | — | `SwapInbound` | inbound recovery tests | several participants; failed DM fetch |
| Identity before the reveal | — | `SwapReveal` | projections, canaries, outbound audit | type-level anonymity (MSW-105); the open-schedule leak (MSW-120) |
| A person has a task and no action (dead end) | — | `SwapGuidance` (classic) | — | queue, pause, the decision-card checks (MSW-176) |
| Parser and codec panic | Kani (bounded) | — | proptest, fuzz | inputs outside the harness bounds |
| Inconsistent requirements | Z3 (finite model) | — | known-bad corpus | rules outside the modeled scope |
| Undefined behaviour | — | — | Miri bounded set | SQLite FFI, child processes |

## Conformance

The Rust state machine and the TLA+ model use overlapping claim, submit, skip,
and expiry vocabulary. The Rust lifecycle reference is checked against
`Assignment` and `SeenLedger` by `proptest-state-machine`. It is a separate
lifecycle model, not a trace-conformance check. The pinned TLC JSON
counterexample is the fallback trace artifact. NDJSON trace validation (MSW-106)
replaces ITF replay until a pinned converter is justified.

## Queue

`SwapClaim.tla` and `SwapFillIn.tla` model the default
`reoffer_after_expiry = never` rule. The host-decides option is not modeled in
those models. `SwapQueue.tla` models the queue: the Ready gate, the claim
window (`Clock <= due`), the D-118 last-resort re-offer, pause/resume with a
frozen clock and a 24-hour title-free deadline shift, the per-participant
claim target, one release wave, the fill-in exclusion, and a missed edit
deadline (D-120): the host decision holds the track, and only the auto-skip
opt-in, after its grace, returns it to the queue. `SwapDelivery.tla` owns
delivery. The model uses a finite roster and a bounded logical clock.

The model includes the transitions behind these Gherkin scenarios: "An expiry
returns the track without a seen mark", "The Ready gate prevents a loop", "The
last-resort rule uses the pair only when nobody else can take it", "The host
starts and stops the queue explicitly", and the paused clock rules. The exact
audit and report text is covered by the Rust tests; the model checks the queue
safety invariants, not the message copy. It does not cover the diversity
preference, the release waves, DST, the claim reminder, or the coverage
report.

The model abstracts wave selection to any injective assignment from eligible
participants to eligible tracks. The real `choose_queue_offers` uses a
deterministic hash and a maximum matching. Every real choice is modeled modulo
the known gaps, the hash ranking, and the diversity preference. Safety over
every modelled wave therefore covers the real wave except for the known gaps
below.

The model fixes the expiry rule to D-118 last-resort. The host-decides
re-offer path is out of scope. The queue admits role Participant only, so a
fill-in is not eligible; the classic fill-in flows are out of scope. The model does not
require a bijection between participants and tracks; a participant can own no
track. The PR and nightly bounds keep two eligible people. The mutation bound
uses a fill-in and a left participant, so the last-resort case where another
person can take the track is exercised there.

The claim cap (MSW-153) is a hard limit: `dispatch_queue_wave_in` skips a
participant whose seen pairs reach `queue_claims_per_participant`, with the
reason "claim cap". The mutation "claim target ignored" removes the guard.

The model treats one wave as one atomic step. The engine matches this
(MSW-156): `dispatch_queue_wave_in` reads the roster, readiness, seen,
expired, active assignments, and tracks after BEGIN IMMEDIATE, in the
transaction that inserts the offers. A pause, a leave, or an expiry that
another writer commits first is visible to the wave. The mutation "ready gate
removed" shows the effect of a stale read. The engine test `a_pause_during_a_wave_stops_the_offer` checks the
interleaving with two connections. `dispatch_queue_release` writes the wave,
the wave mark, and the audit entry in the same transaction.

The model fixes the claim window and claim target to one constant for the
event. The engine can edit these settings mid-event; a mid-event change is not
modeled. The model starts after the start gate: it does not check the
`people == tracks` and `claims < tracks` preconditions of
`start_queue_event`. `expire_offer` is test/sim-only and has a check-then-update
between its status read and the transaction; the production expiry path in
`tick_deadlines` reads inside the transaction, and the model follows the
production path.

The queue Gherkin scenarios and Rust tests are the evidence for the excluded
parts. Do not claim formal coverage for the diversity preference, the release
waves, DST, reminders, the non-default expiry presets, the host-decides
re-offer, or the coverage report.


## Inbound recovery

`SwapInbound.tla` models one participant, files `1..N` in send order, and one
edit deadline. The gateway gives a live event only while the session is ready.
Discord does not replay a gap. The backfill reads the DM channel after the
cursor, one message at a time. A disconnect or a restart holds live events and
the deadline tick until the backfill after the next ready session ends.

A restart after an outage holds a deadline inside the outage (D-054). The tick
records no expiry and no overdue mark for a held deadline. The host gets one
welcome-back card. Only the host action `HostExtend` moves the deadline, by
the outage length. The app judges lateness by the send time of the message. A
late file still counts while the deadline is held or the overdue decision is
open.

The model checks these properties:

- `ExactlyOnce`: the app processes each message at most once.
- `OnTimeAccepted`: the app never rejects a message sent before the current
  deadline as late.
- `CursorSafe`: every message at or before the cursor is processed, or the
  backfill holds the message.
- `NoPenaltyForOutage`: no expiry happens at a deadline inside an app outage,
  also while the welcome-back card waits for the host. No expiry happens while
  an on-time file from a gap waits for the backfill.
- `DeadlineOnlyByHost`: the deadline equals the start deadline plus the
  extensions that the host granted.
- `NoLostMessage` (liveness, `SPECIFICATION Spec`): every sent message is
  processed at last. The spec has weak fairness on the live queue, the
  backfill, the reconnect, the restart, and the outage hold. The host action
  has no fairness: the host can wait. Crashes and disconnects are bounded.

The model covers `Supervisor::run` (the `disconnected` and `reconnected`
calls), `InboundService::reconnected`, `disconnected`, `tick_deadlines`,
`startup_recovery`, `backfill_users`, `attachment`, `submit_inner` (the
lateness check), `recover_outage`, `extend_after_outage`, and the outage hold
in the engine `tick_deadlines`. `Expire` stands for an offer strike or an
overdue mark. It never advances a round.

The model does not cover the claim interaction: Discord does not deliver a
button press from an outage, so the hold keeps the offer open. It does not
model the 60-second restart threshold, several participants, several events, a
failed DM fetch, the clock skew window of the claim cutoff, or the host
keep-waiting choice. A gateway gap holds the tick but opens no welcome-back
card. Only an app outage opens a card.

## Restore check

`SwapRestore.tla` models D-090. The database holds the seen ledger and the
outbox. A restore puts both back to the backup, marks each person as unread,
and pauses all claims and sends. The bot's DM and thread history (`got`)
never goes back. The check reads one person at a time. A read adds the
tracks in that person's DMs to the seen ledger and removes a queued file
that is already in a DM. The pause ends when each person is read, or when the
host chooses "Send to the others". After that choice, only the unread people
wait. A person stays unread until a read succeeds or the host removes the
person. A failed or partial read is a stutter step.

The model checks these properties:

- `NoRepeat`: no person gets a new turn on a track that they already got,
  across any number of backups and restores.
- `NoDuplicateFile`: no track file reaches the same person two times.
- `SeenCoversDms`: for each person that the bot can reach, the seen ledger
  holds every DM track of that person.

The mutation set removes the pause, the merge of the DM tracks, the hold on a
press, the hold on a send, the hold on an unread person after "Send to the
others", the hold on a removed person, and the outbox cleanup. Each mutation
breaks `NoRepeat` or `NoDuplicateFile`.

The model covers `restore_backup`, `mark_pending`, `recover`,
`cancel_delivered_files`, `send_to_others`, the send gate `due_rows`, and the
pause answer in `InboundService::handle`. It does not model an offer, a skip,
a submission, a leave, a late join, or a different bot account. Those are
covered by tests in `crates/swap-engine/tests/restore_recovery.rs` and
`crates/swap-engine/tests/inbound_recovery.rs`.

## Trace validation

MSW-106 links the models to the engine. `swap-sim` runs the real engine with a
fixed seed and a virtual clock. It writes three NDJSON traces: claim, schedule,
and reveal. `scripts/trace_check.py` replays each trace against the action
predicates in `SwapClaim.tla`, `SwapSchedule.tla`, and `SwapReveal.tla`. TLC
still checks the models. The checker is a second reader of the same rules.

The checker fails when:
- an action is not enabled in the current model state;
- the recorded next state is not the model next state;
- an invariant is false after a step;
- the step number, event id, or time is out of order.

Each trace holds one line per traced model step. A failure prints the first
divergent step, the trace line, the disabled precondition for an enabledness
failure, the expected and actual value for a state mismatch, the invariant
detail for an invariant failure, and a prefix replay command. The command
replays the trace to the failing step.

Covered model steps:

| Engine action | Trace action | Model | TLA+ action |
|---|---|---|---|
| `open_round` offers | `OpenRound` | `SwapClaim` | `Offer` for each offer |
| `claim` | `Claim` | `SwapClaim` | `Claim` |
| `submit` | `Submit` | `SwapClaim` | `Submit` |
| `expire_offer` | `Expire` | `SwapClaim` | `Expire` |
| `skip` on an offer | `SkipBefore` | `SwapClaim` | `SkipBefore` |
| `skip` on a claim | `SkipAfter` | `SwapClaim` | `SkipAfter` |
| `generate_schedule` | `AssignPlan` | `SwapSchedule` | `AssignRound` for each round |
| `start_event` | `Seal` | `SwapSchedule` | `Seal` |
| `open_round` active set | `OpenRound` | `SwapReveal` | `Claim` for each pair |
| `submit`, `skip`, `expire_offer` | `Resolve` | `SwapReveal` | `Resolve` |
| last round opened | `CompletePlan` | `SwapReveal` | `CompletePlan` |
| `start_event` commitment | `VerifyCommitment` | `SwapReveal` | `VerifyCommitment` |
| `reveal_with_channel` press | `HostPress` | `SwapReveal` | `HostPress` |
| `reveal_with_channel` publish | `Publish` | `SwapReveal` | `Publish` |

The trace holds opaque participant ids, track codes, assignment ids, and model
state. It holds no names, files, Discord URLs, or absolute paths. A fixed seed
and clock produce a byte-identical trace. `crates/swap-sim/tests/trace.rs`
compares the trace with `specs/tla/traces/` and fails when the engine and the
golden trace differ.

The golden files are `classic-4.claim.ndjson`, `classic-4.schedule.ndjson`, and
`classic-4.reveal.ndjson`. The roster has four participants and three exchange
rounds. The default profile cycle covers all six claim actions.

The harness refuses a plan with a different last-round window, a partial round,
a fallback phase, a group count above one, or a re-offer policy other than
`never`. The trace model keeps one claim window and one group.

### Trusted gap

The checker is a hand transcription of the TLA+ predicates. A wrong
transcription can accept a bad trace. The models remain the source of truth and
TLC checks them. The self-test removes the invariant check and requires the gate
to fail. Three model mutations also make a golden trace fail. The trace is one
deterministic scenario; it is not a proof for every roster or seed.

These actions and modes are outside the current trace scope:
- the durable delivery loop (`SwapDelivery.tla` has its own TLC and mutation
  coverage);
- fill-in, leave, restore, and the queue (#72 and MSW-038);
- group plans, fallback phases, away ranges, capped flexible plans, and manual
  edits;
- host decisions, deadline moves, extension, `Pause`, `Resume`, and `Reject`;
- the UI, the Tauri host, Discord transport, and wall-clock time;
- the actual reveal text, the message split, redaction, and the ZIP export.

The reveal trace uses the model's abstract fact set. The `facts` field in the
`Publish` step is the actual reveal fact set. The checker requires every actual
fact to be in the model projection. It does not compare the text.

### Corrupted traces and checker mutations

`scripts/trace_check.py --selftest` changes a golden trace and requires the
checker to fail at the expected step and for the expected reason:
- a wrong action name: disabled;
- a wrong action order: continuity;
- a forged seen pair: `NoRepeat`;
- a forged expiry: `NoExpiredReoffer`;
- a reveal without a host press: disabled.

The same self-test runs four seeded checker defects. Each defect must make the
golden trace fail:
- a claim window off by one: next state;
- a schedule round counter that skips a round: next state;
- a reveal projection without assignment facts: next state;
- a removed invariant check: the forged-seen and forged-expiry cases report
  next-state instead of invariant, so the reason assertion fails.

`python3 scripts/trace_check.py --selftest --mutant ignore-invariants` must
fail with the reason mismatch. `scripts/trace-check.sh` runs the coverage
table, the golden traces, the corrupted traces, and the checker mutations. It
takes about one second. The `trace-pr` job in `formal.yml` runs it on a mapped
or trace-scope change after a compile of the emitter. The `tla-nightly` job
runs the replay as a backstop for a direct push.

## Discord transport

There is no official Discord bot emulator. The repository tests the transport in
three layers:

- `FakeDiscord` for the `DiscordPort` contract;
- fake gateway sessions for the supervisor;
- `crates/swap-discord/tests/setup_http.rs` uses Twilight's HTTP proxy setting
  and a local Wiremock server for the real setup, DM, and file serializers.
  Run it with `cargo test -p swap-discord --features test-proxy --test setup_http`.

The local mock does not cover gateway WebSocket identification or Discord rate
limits. A live test guild still needs a human and a token.

## Anonymity

TLA+ cannot prove noninterference end to end. Use participant projections,
canary strings, outbound-effect audits, log scans, and adversarial review. Use
TLA+ only for the reveal gate and the modeled outbound schema. Type-level
anonymity (MSW-105) makes a leak a compile error for the wrapped values.

The reveal model permits the D-045 open-schedule assignment view and forbids
seed owners, titles, and comments before the reveal. The current open-schedule
response still exposes those facts (MSW-120). The model records the required
behaviour, not the gap.

Module metadata is scrubbed. Non-module audio and zip files pass through
unchanged, so ID3, Vorbis, and WAV LIST tags remain a residual anonymity risk.
The default allowlist includes audio. Treat this as a product decision, not a
scrub claim.

## Release gate

A failure in a model that exists for a release blocks that release unless the
team fixes it, retires the model in the same change, or records a tracked
waiver with a reason and expiry. `v0.1.0` is blocked only by the models that
exist at `v0.1.0` (the claim model and the parser tests). The schedule, queue,
delivery, and reveal models exist and are required before 1.0.0.

## Commands

```bash
scripts/formal/check.sh          # TLA+ PR models + mutations
scripts/formal/check.sh nightly  # deeper models
TLA_WORKERS=4 scripts/formal/check.sh   # match the 4-core CI runner
node scripts/formal/changed.mjs origin/main   # does this branch touch a model?
node scripts/formal/changed.mjs --trace origin/main   # does it touch the trace scope?
scripts/requirements-check.sh    # requirement consistency + known-bad corpus
scripts/requirements-check.sh --check   # fail when the report is stale
scripts/trace-check.sh           # replay golden traces + corruptions + mutations
scripts/trace-check.sh --emit    # regenerate the golden traces first
cargo test -p swap-sim --test trace    # emitter determinism + golden lock
cargo run -p swap-sim --bin emit-trace -- --out specs/tla/traces
cargo test -p swap-core --test assignment_machine
cargo test -p swap-discord custom_id   # custom-ID property tests
cargo test -p swap-files scrub         # module-scrub property tests
scripts/miri.sh --all                  # Miri, nightly-2026-11-20
scripts/kani.sh                        # Kani 0.68.0
scripts/fuzz.sh --check                # build the fuzz targets
scripts/fuzz.sh --run                  # 60 seconds per target
scripts/loom.sh                        # Loom queue model
scripts/kani.sh --mutations            # D-075: one broken variant per harness
```

## Change rules

- Update the model and the Rust code in the same PR when a modeled action
  changes.
- Regenerate the golden traces when a traced engine action changes. Review the
  trace diff like a model change.
- Update `specs/tla/README.md` and `specs/tla/mapping.json` when a property,
  bound, or mapping changes.
- A change to a PRD requirement, EVENT_SETTINGS row, decision, or Gherkin
  scenario in the modeled scope updates `specs/requirements/` and runs
  `scripts/requirements-check.sh` in the same PR. Review the model change like
  a test.
- Run the mutation set after a model change.
- Do not weaken a property to make a check pass. Report the finding.
- If the model and the code disagree, decide which one is wrong before editing
  either.
- Do not delete a known-bad case, a seeded mutation, or a coverage-gap test to
  make the requirement gate pass.
