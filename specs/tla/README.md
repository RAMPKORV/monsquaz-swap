# TLA+ models

The models describe the event rules, not the implementation. See
`docs/FORMAL_METHODS.md` for scope, bounds, and maintenance.

## Files

- `SwapClaim.tla`: claim, offer, custody, expiry, skip, and submit.
- `SwapClaimPR.tla`: 2 participants × 2 tracks, 3 ticks.
- `SwapClaimNightly.tla`: 3 participants × 3 tracks, 2 ticks.
- `SwapClaimMutation.cfg`: 3 participants × 3 tracks, a zero claim window, and one clock tick for the mutation set.
- `SwapDelivery.tla`: durable outbox, send attempts, acknowledgements, the
  retry cap, host alerts, and dedupe.
- `SwapDeliveryPR.tla`: 3 effects, 2 attempts.
- `SwapDeliveryNightly.tla`: 4 effects, 3 attempts.
- `SwapDeliveryMutation.tla` and `.cfg`: duplicate-key bounds for the mutation set.
- `SwapSchedule.tla`: classic seed round R1, exchange rounds R2..RN, the plan,
  group rotation, and the fallback-phase flag.
- `SwapSchedulePR.tla`: 4 participants × 4 tracks, 3 exchange rounds, one group.
- `SwapScheduleGroupPR.tla`: 4 participants × 4 tracks, 2 groups of 2, 2
  exchange rounds. It keeps `GroupContainment` non-vacuous in the PR gate.
- `SwapScheduleNightly.tla`: 6 participants × 6 tracks, 2 groups of 3, 4
  exchange rounds, one round per phase.
- `SwapScheduleMutation.tla` and `.cfg`: the grouped 6 × 6 bound for the
  schedule mutation set.
- `SwapReveal.tla`: the host reveal gate, the event state, active assignments,
  the participant projection, and the stream-safe presenter.
- `SwapRevealPR.tla`: 2 participants × 2 tracks, hidden schedule.
- `SwapRevealNightly.tla`: 3 participants × 3 tracks, open schedule.
- `SwapRevealMutation.tla` and `.cfg`: the 2 × 2 hidden-schedule mutation set.
- `SwapRevealOpenMutation.cfg`: the 2 × 2 open-schedule mutation set.
- `traces/classic-4.claim.ndjson`: the golden claim trace from `swap-sim`.
- `traces/classic-4.schedule.ndjson`: the golden schedule trace.
- `traces/classic-4.reveal.ndjson`: the golden reveal trace.

## Properties

Claim properties:

| Property | Meaning | Requirement |
|---|---|---|
| `NoRepeat` | A seen pair is never offered again. | PRD REQ-SCHED-001 |
| `NoOwnTrack` | A participant never holds their own track. | PRD REQ-SCHED-001 |
| `NoOwnOffer` | A participant is never offered their own track. | PRD REQ-SCHED-001 |
| `AtMostOneOfferPerTrack` | A track has at most one open offer. | PRD REQ-SCHED-003 |
| `AtMostOneOfferPerPerson` | A participant has at most one open offer. | PRD REQ-SCHED-003 |
| `AtMostOneActivePerPerson` | A participant has at most one open offer or held track. | PRD REQ-SCHED-003 |
| `NoExpiredReoffer` | An expired pair is never offered again under the default `never` setting. | PRD REQ-DELIVERY-002 |
| `TypeOK` | Variables have the expected shape. | model hygiene |

Delivery properties:

| Property | Meaning | Requirement |
|---|---|---|
| `SentWereEnqueued` | A sent effect was enqueued first. | PRD REQ-DELIVERY-002 |
| `AckedWereSent` | An acknowledgement refers to a sent effect. | PRD REQ-DELIVERY-002 |
| `AckedWereEnqueued` | An acknowledgement refers to an enqueued effect. | PRD REQ-DELIVERY-002 |
| `NoLostEffect` | Every enqueued effect is pending, acknowledged, or failed. | PRD REQ-DELIVERY-002 |
| `FailedWereEnqueued` | A failed effect was enqueued first. | PRD REQ-DELIVERY-002 |
| `FailedWereAlerted` | Every failed effect queued a host alert. | PRD REQ-DELIVERY-002 |
| `TerminalExclusive` | An effect is not both acknowledged and failed. | PRD REQ-DELIVERY-002 |
| `UniqueKeys` | Dedupe keys are unique. | PRD REQ-DELIVERY-002 |
| `AttemptsBounded` | The attempt counter stays within the bound. | model hygiene |
| `TypeOK` | Variables have the expected shape. | model hygiene |

Schedule properties:

| Property | Meaning | Requirement |
|---|---|---|
| `CompleteRounds` | R1 covers every track with its owner. Every planned exchange round gives one track to each participant and one participant to each track. | PRD REQ-SCHED-002, REQ-SCHED-003 |
| `NoRepeat` | No participant-track pair appears in two exchange rounds. | PRD REQ-SCHED-001 |
| `NoOwnTrack` | No exchange round gives a participant the track they seeded. | PRD REQ-SCHED-001 |
| `GroupContainment` | A participant receives a track from the group one phase step forward. A fallback phase can use the global pool. | PRD REQ-GROUP-002, REQ-GROUP-004 |
| `SealedPlanComplete` | A locked plan has every exchange round. | PRD REQ-SCHED-004 |
| `TypeOK` | Variables have the expected shape. | model hygiene |

Reveal properties:

| Property | Meaning | Requirement |
|---|---|---|
| `NoRevealBeforeHostAction` | The reveal is not published before the one-shot host command. | PRD REQ-REVEAL-001 |
| `NoRevealWithActiveAssignments` | The reveal is not published while an assignment is active. | PRD REQ-REVEAL-001 |
| `NoBlockedPressPublishes` | A publish requires a host press whose eligibility snapshot was true. A blocked press is rejected and consumed. | PRD REQ-REVEAL-001 |
| `NoIdentityBeforeReveal` | Before the gate, the participant projection has no seed owner, title, or comment fact in any mode. It has no editor assignment fact in hidden mode. An open schedule can show the editor assignment (D-045). | PRD REQ-ANON-001, REQ-ANON-004 |
| `StreamSafeDefault` | Stream-safe is on at Init. While it is on, the presenter has no identity or assignment fact. It turns off only after host confirmation, before or after publish. | PRD REQ-ANON-007, REQ-REVEAL-003 |
| `PublishedImpliesPlanComplete` | A reveal is published only after the plan is complete. | PRD REQ-REVEAL-001 |
| `PublishedImpliesCommitmentVerified` | A reveal is published only after the commitment is verified. | PRD REQ-SCHED-005 |
| `TypeOK` | Variables have the expected shape. | model hygiene |

Every checked property has a mutation that makes TLC report that same
invariant. `OneTrackPerPerson` is kept as an implied reader property and is
covered by `AtMostOneActivePerPerson`. The script rejects parse errors and
unrelated failures. `scripts/formal/check.sh` runs every model and every
mutation set.

The schedule mutation set breaks `TypeOK`, `CompleteRounds` (the seed round and
the exchange matching), `NoRepeat`, `NoOwnTrack`, `GroupContainment`, and
`SealedPlanComplete`. The reveal mutation set breaks `TypeOK`,
`NoRevealBeforeHostAction`, `NoRevealWithActiveAssignments`,
`NoIdentityBeforeReveal` (a hidden-mode assignment leak, open-mode owner, title,
and comment leaks, and a seed owner as an open assignment),
`StreamSafeDefault` (default off, an unconfirmed disable, and a full presenter),
`NoBlockedPressPublishes`, `PublishedImpliesPlanComplete`, and
`PublishedImpliesCommitmentVerified`.

## Trace validation

The files under `traces/` are real engine traces from `swap-sim`. The harness
uses a fixed seed and a virtual clock. It writes one NDJSON line per traced
model step with the model state before and after. Participant ids are opaque.
The trace holds no names, files, URLs, or paths.

`scripts/trace_check.py` replays a trace against a transcription of the action
predicates. It checks that each action is enabled, that the next state matches,
and that every invariant holds after every step. A failure prints the first
divergent step, the trace line, the disabled precondition for an enabledness
failure, the expected and actual value for a state mismatch, the invariant
detail for an invariant failure, and a prefix replay command.

| Model | Action | Trace action |
|---|---|---|
| `SwapClaim` | `Offer`, `Claim`, `Expire`, `SkipBefore`, `Submit`, `SkipAfter` | `OpenRound`, `Claim`, `Expire`, `SkipBefore`, `Submit`, `SkipAfter` |
| `SwapSchedule` | `AssignRound`, `Seal` | `AssignPlan`, `Seal` |
| `SwapReveal` | `Claim`, `Resolve`, `CompletePlan`, `VerifyCommitment`, `HostPress`, `Publish` | `OpenRound`, `Resolve`, `CompletePlan`, `VerifyCommitment`, `HostPress`, `Publish` |

The whole event is one deterministic scenario with four participants and three
exchange rounds. The default profile cycle covers all six claim actions. The
harness refuses a partial plan, a fallback phase, a group count above one, a
different last-round window, and a re-offer policy other than `never`.

**Trusted gap.** The checker is a hand transcription. A wrong transcription can
accept a bad trace. TLC still checks the models. The self-test removes the
invariant check and requires the gate to fail. Three model mutations also make
a golden trace fail. Delivery, fill-in, leave, restore, the async queue, group
plans, fallback phases, away ranges, capped flexible plans, manual edits, host
deadline actions, `Reject`, `Pause`, `Resume`, the UI, Discord, wall-clock time,
the reveal text, the message split, redaction, and the ZIP export are outside
the trace scope. The reveal trace uses the model's abstract fact set; the
checker checks that the actual reveal facts are in that set.

Corrupted traces must fail at the expected step and for the expected reason. The
self-test covers a wrong action, a wrong order, a forged seen pair, a forged
expiry, and a reveal without a host press.

The self-test also removes the invariant check. The forged cases then report
`next-state` instead of `invariant`, and the reason assertion fails:

```bash
python3 scripts/trace_check.py --selftest --mutant ignore-invariants
```

## Mapping

`mapping.json` lists the Rust files and functions that each model covers. The
CI formal gate reads it through `scripts/formal/changed.mjs`. The `trace` object
lists the emitter, checker, and golden trace scope for the trace gate. Keep the
table below and `mapping.json` in sync.

| TLA+ | Rust / SQLite |
|---|---|
| `phase[t][p]` | `assignments.status` |
| `seen` | `seen_pairs` primary key |
| `banned` | `expired_pairs` primary key; the trace derives it from `assignments.status = 'expired'` under the default `never` policy |
| `holder[t]` | active assignment plus `tracks.state` |
| `due[t][p]` | `assignments.due_at` in UTC seconds |
| `now` | injected clock value |
| `enqueued` | `deliveries` rows |
| `pending` | `deliveries.status = 'pending'` |
| `sent` | a send attempt was made |
| `acked` | `deliveries.status = 'sent'` |
| `failed` | `deliveries.status = 'failed'` |
| `alerted` | a committed `audit_log` row `delivery.failed` |
| `Key[e]` | `deliveries.id` (the dedupe key) |
| `plan[r][t]` | a plan assignment row for exchange round `r-2`; R1 seeds from `tracks.owner_id` |
| `Owner[t]` | `tracks.owner_id` |
| `GroupOf[p]` | the plan group shape |
| `PhaseOf(r)`, `Cadence` | the plan phase windows |
| `FallbackPhases` | phases with `GroupPhase.global_pool = true` |
| `RoundKind` | `event_rounds.kind` |
| `eventState` | `events.state` (`Active`, `Paused`, `Reveal`) |
| `hostAction`, `hostCommand`, `hostEligible` | the host reveal command; `hostCommand` is the one-shot token, `hostEligible` is the press-time eligibility snapshot, `hostAction` is the successful command history, and the audit row is written only after a successful publish. A blocked press is rejected and consumed; the host must press again. |
| `active` | active `assignments` rows |
| `planComplete`, `commitmentVerified` | `PlanNotFinished` and `verify_plan_commitment` |
| `projection` | the participant-facing reveal payload; the open schedule includes assignment facts (D-045) |
| `presenter` | the presenter window projection |
| `streamSafe`, `confirmed` | the presenter stream-safe switch and its confirmation dialog |

The `banned` set is the expired-pair rule under `reoffer_after_expiry = never`.
`SwapClaim.tla` models that default setting only. The after-cooldown, last-resort,
and host-decides options are not modeled. `expired_pairs` stores the backing
rows (MSW-085). The model keeps `NoExpiredReoffer` for the default setting. The
engine has regression tests for the other three options.

## Gaps

`SwapAsync.tla` does not exist. The async queue, expiry protection presets,
claim reminder, and zoned release have no TLA+ model. Their Gherkin scenarios
and Rust tests are the current evidence. Do not claim formal coverage for these
rules. The async model is issue MSW-038.

The schedule model assumes strict participation. Flexible handoff caps, away
ranges, fill-ins, bench states, and manual edits are outside the checked bound.
`Seal` models the plan lock only. It does not model the `start_event`
preconditions: the closed seed round, departed participants and explicit gaps,
or commitment verification. Those gates are outside the checked bound.
The model supports `FallbackPhases`, but the checked bounds use an empty set.
The group bounds keep the group sizes equal because the classic group planner
requires one track per participant per group.

The reveal model abstracts the participant projection to four fact kinds:
seed owner, title, comments, and editor assignment. The open projection
excludes the seed owner from editor assignments. `NoIdentityBeforeReveal`
rejects any assignment fact whose `who` equals the track owner. The model does
not model opaque assignment text, the Discord message split, redaction, or the
ZIP export.
Atomic publish is structural: one action sets the state and the projection.
The model assumes the plan and commitment predicates are true or false by
their own actions; it does not recompute the commitment hash.

The open schedule shows editor assignment facts before the reveal (D-045). It
never shows seed owners, titles, or comments. **Known code gap (MSW-120):** the
current engine `participant_schedule` and the Discord `handle_schedule` still
send owner names, titles, and comments in open mode. The model forbids that
leak. Do not treat the current open-schedule response as a legal behaviour.
`mapping.json` lists both projection functions, so a fix to MSW-120 runs the
reveal gate. The test
`participant_schedule_redacts_by_default_and_opens_on_request` is not mapped
because its open branch asserts the gap.

The stream-safe switch is a UI control (`ui/src/views/Reveal.tsx` and
`ui/src/App.tsx`). It is not listed in `mapping.json`, so a UI-only presenter
change does not trigger the formal gate. The model checks the protocol, not the
rendering.

The host command is a one-shot token. `HostPress` snapshots whether the
assignment set, plan, and commitment allow a publish. `Publish` requires that
snapshot. `Reject` consumes the token and the snapshot when the press is
blocked; a later publish requires a new host call. The audit row is written
only after a successful publish.

## Bounds

The claim PR model is 2×2×3 with 750 distinct states. The claim nightly model is
3×3×2 with 2,338,158 distinct states. The delivery PR model is 3 effects × 2
attempts with 343 distinct states. The delivery nightly model is 4 effects × 3
attempts with 6,561 distinct states.

The schedule PR model is 4 participants × 4 tracks × 3 exchange rounds with 82
distinct states. The grouped PR model is 4 participants × 4 tracks, 2 groups
of 2, and 2 exchange rounds, with 10 distinct states. The schedule nightly model
is 6 participants × 6 tracks, 2 groups of 3, and 4 exchange rounds, with 1,445
distinct states and a 2-second runtime on 24 workers.

The reveal PR model is 2 participants × 2 tracks with a hidden schedule and
867 distinct states. The reveal nightly model is 3 participants × 3 tracks
with an open schedule and 27,651 distinct states; both finish in about one
second on 24 workers.

Do not raise the bounds in a PR without measuring the state count and the
runtime.

## Commands

```bash
scripts/formal/check.sh                 # every PR model and mutation set
scripts/formal/check.sh nightly         # every nightly model
node scripts/formal/changed.mjs origin/main   # does this branch touch a model?
scripts/trace-check.sh                  # replay the golden traces and self-test
scripts/trace-check.sh --emit           # regenerate the golden traces first
cargo test -p swap-sim --test trace     # emitter determinism and golden lock
node scripts/formal/changed.mjs --trace origin/main   # does this branch touch the trace scope?
```

`scripts/formal/check.sh` downloads the mirrored TLA+ 1.8.0 asset and verifies
its SHA-256 pin. The pin and update procedure are in `docs/FORMAL_METHODS.md`.
