# TLA+ models

The models describe the event rules, not the implementation. See
`docs/FORMAL_METHODS.md` for scope, bounds, and maintenance.

## Files

- `SwapClaim.tla`: claim, offer, custody, expiry, skip, and submit.
- `SwapClaimPR.tla`: 2 participants × 2 tracks, 3 ticks.
- `SwapClaimNightly.tla`: 3 participants × 3 tracks, 2 ticks.
- `SwapClaimMutation.cfg`: 3 participants × 3 tracks, a zero claim window, and one clock tick for the mutation set.
- `SwapDelivery.tla`: durable outbox, sends with a nonce, lost responses,
  acknowledgements, the retry budget, host alerts, dedupe, crashes, and
  restarts.
- `SwapDeliveryPR.tla`: 3 effects, 2 attempts, 1 crash.
- `SwapDeliveryNightly.tla`: 4 effects, 3 attempts, 2 crashes.
- `SwapDeliveryMutation.tla` and `.cfg`: duplicate-key bounds for the mutation set.
- `SwapSchedule.tla`: classic seed round R1, exchange rounds R2..RN, the plan,
  group rotation, the fallback-phase flag, and the seen ledger. `Seen` is a set
  of person-track pairs that the plan may never assign (MSW-267).
- `SwapSchedulePR.tla`: 4 participants × 4 tracks, 3 exchange rounds, one group.
- `SwapScheduleGroupPR.tla`: 4 participants × 4 tracks, 2 groups of 2, 2
  exchange rounds. It keeps `GroupContainment` non-vacuous in the PR gate.
- `SwapScheduleNightly.tla`: 6 participants × 6 tracks, 2 groups of 3, 4
  exchange rounds, one round per phase.
- `SwapScheduleMutation.tla` and `.cfg`: the grouped 6 × 6 bound for the
  schedule mutation set. It carries one seen pair, `<<p1, t4>>`, so the
  `NoSeenRepeat` mutation is reachable.
- `SwapGroupLevel.tla`: the nested group level (MSW-071). Each phase places the
  ring, and a person takes a track only from that ring. It checks no own track,
  a complete matching, the nested ring rule, and no repeat across phases.
- `SwapGroupLevelPR.tla` and `.cfg`: 6 participants × 6 tracks, 2 rings of 3,
  2 phases.
- `SwapGroupLevelMutation.cfg`: the PR bound for the nested-level mutation set.
- `SwapRotation.tla`: the three rotation modes on a small finite world
  (MSW-160). Each round is one phase. It checks no repeat, no own track, one
  track per person, the group rule, and that a re-split keeps each person
  with their own track and keeps the group sizes.
- `SwapRotationPR.tla`: 4 participants × 4 tracks × 3 rounds with 2 groups.
  `SwapRotationPR.cfg`, `SwapRotationTrackPoolsPR.cfg`, and
  `SwapRotationMergeResplitPR.cfg` set one rotation value each. All three run
  in the formal gate with their mutations.
- `SwapReveal.tla`: the host reveal gate, the event state, active assignments,
  the participant projection, the stream-safe presenter, and the album art
  (D-137): the host can change it until the reveal, the publish posts it
  before the album, and it never changes after the reveal.
- `SwapRevealPR.tla`: 2 participants × 2 tracks, hidden schedule.
- `SwapRevealNightly.tla`: 3 participants × 3 tracks, open schedule.
- `SwapRevealMutation.tla` and `.cfg`: the 2 × 2 hidden-schedule mutation set.
- `SwapRevealOpenMutation.cfg`: the 2 × 2 open-schedule mutation set.
- `traces/classic-4.claim.ndjson`: the golden claim trace from `swap-sim`.
- `traces/classic-4.schedule.ndjson`: the golden schedule trace.
- `traces/classic-4.reveal.ndjson`: the golden reveal trace.
- `SwapFillIn.tla` (MSW-131): fill-in tiers, chain budget, host list,
  claim/edit/host windows, leave gaps, restore invitations, and no-auto-advance.
- `SwapFillInPR.tla` and `.cfg`: 3 participants × 3 tracks × 1 round, positive
  windows, no tick. It keeps the tier and host paths reachable.
- `SwapFillInLeave.tla` and `SwapFillInLeavePR.cfg`: 2 participants × 2 tracks ×
  2 rounds, 1 tick, zero windows. It keeps the leave, gap, and restore paths
  small.
- `SwapFillInNightly.tla` and `.cfg`: 2 participants × 2 tracks × 2 rounds,
  3 ticks, positive windows, restore window 2.
- `SwapFillInMutation.tla` and `.cfg`: 3 participants × 3 tracks × 1 round,
  positive windows, no tick.
- `SwapFillInLeaveMutation.tla` and `.cfg`: 2 participants × 2 tracks ×
  2 rounds, 1 tick, zero windows.
- `SwapFillInOwner.tla`, `SwapFillInOwnerMutation.tla`, and
  `SwapFillInOwnerMutation.cfg`: 1 participant × 1 track that the participant
  owns. The planned owner guard keeps the base model safe; the mutation removes
  it.
- `SwapHolePR.tla` and `.cfg` (MSW-110): 2 participants × 2 tracks ×
  1 round. One planned cell belongs to a participant in `Unavailable`, so the
  round opens with a hole. The hole, its fill-in card, and the pass are
  reachable.
- `SwapHoleMutation.tla`: the hole mutation wrapper. It checks that a hole is
  never offered to the track seeder and never marks the pair seen.
- `SwapQueue.tla`: the Ready gate, the claim window, the fixed expiry rule
  (no pause, no cooldown, last-resort re-offer; D-117, D-118), pause/resume,
  the claim target, one wave, and a missed edit deadline: a host decision
  holds the track, and only the auto-skip opt-in returns it (D-120).
- `SwapQueuePR.tla`: 2 participants × 2 tracks, 3 ticks, one claim each.
- `SwapQueueNightly.tla`: 3 participants × 2 tracks, 6 ticks, one claim each,
  with a left participant.
- `SwapQueueMutation.tla` and `.cfg`: the 4 × 4 structural mutation set.
- `SwapWriter.tla`: the single-writer guard, the fencing epoch, the lease
  heartbeat, takeover, and fenced sends.
- `SwapWriterPR.cfg`: 2 machines, epoch 4, 4 ticks.
- `SwapWriterNightly.cfg`: 3 machines, epoch 5, 5 ticks.
- `SwapWriterMutation.tla` and `.cfg`: the 2-machine mutation set.
- `SwapInbound.tla`: inbound DM recovery. It models live events, the cursor
  backfill, a disconnect, a reconnect, a crash, a restart, the outage hold, the
  host extension, and the deadline tick. The configs use `SPECIFICATION Spec`, so TLC
  checks the liveness property too.
- `SwapInboundPR.cfg`: 2 messages, 3 ticks, 1 crash, 1 disconnect.
- `SwapInboundNightly.cfg`: 3 messages, 4 ticks, 1 crash, 2 disconnects.
- `SwapInboundMutation.tla` and `.cfg`: the PR bound for the mutation set.
- `SwapGuidance.tla` (MSW-176): the participant and host flow states, the copy
  catalog, the decision queue, and the mission-control next action.
- `SwapGuidancePR.cfg`: 2 people, 2 rounds.
- `SwapGuidanceNightly.cfg`: 3 people, 2 rounds.
- `SwapGuidanceMutation.tla` and `.cfg`: the PR bound for the mutation set and
  the reachability witnesses.
- `SwapClaimInductive.tla` and `SwapDeliveryInductive.tla` (MSW-108): the
  Apalache inductive-invariant checks. TLC does not run them.
  `scripts/formal/apalache.sh` runs them. The `@type` comments in
  `SwapClaim.tla` and `SwapDelivery.tla` are for Apalache; TLC ignores them.
- `SwapRestore.tla`: the restore check (D-090). A restore rolls the seen
  ledger and the outbox back to a backup. The bot's DM and thread history
  does not roll back. Claims and sends wait until the check reads each
  person, or only for the unread people after "Send to the others". A person
  stays unread until a read succeeds or the host removes the person.
- `SwapRestorePR.cfg` and `SwapRestorePR.tla`: 3 people, 3 tracks, 2 restores.
  The mutation set uses the same bound.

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
| `NoExpiredReoffer` | This model never offers an expired pair again. The last-resort re-offer (D-118) is in `SwapQueue`; a stricter model is still safe for these invariants. | PRD REQ-DELIVERY-002 |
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
| `NoDuplicateDelivery` | Discord stores each effect at most once across retries and crashes. | PRD REQ-DELIVERY-002 |
| `EventuallyTerminal` | Under weak fairness, every enqueued effect becomes acknowledged or failed (liveness). | PRD REQ-DELIVERY-002 |
| `TypeOK` | Variables have the expected shape. | model hygiene |

Schedule properties:

| Property | Meaning | Requirement |
|---|---|---|
| `CompleteRounds` | R1 covers every track with its owner. Every planned exchange round gives one track to each participant and one participant to each track. | PRD REQ-SCHED-002, REQ-SCHED-003 |
| `NoRepeat` | No participant-track pair appears in two exchange rounds. | PRD REQ-SCHED-001 |
| `NoOwnTrack` | No exchange round gives a participant the track they seeded. | PRD REQ-SCHED-001 |
| `NoSeenRepeat` | No exchange round gives a participant a pair that the seen ledger holds. | PRD REQ-SCHED-001 |
| `GroupContainment` | A participant receives a track from the group one phase step forward. A fallback phase can use the global pool. | PRD REQ-GROUP-002, REQ-GROUP-004 |
| `SealedPlanComplete` | A locked plan has every exchange round. | PRD REQ-SCHED-004 |
| `TypeOK` | Variables have the expected shape. | model hygiene |

Rotation properties:

| Property | Meaning | Requirement |
|---|---|---|
| `NoRepeat` | A pair seen in an earlier round is not assigned again. | PRD REQ-SCHED-001 |
| `NoOwnTrack` | The plan never assigns a person their own track. | PRD REQ-SCHED-001 |
| `AtMostOneTrackPerPerson` | A person holds at most one track in a round. | PRD REQ-SCHED-001 |
| `GroupRule` | A person gets only a track from the pool in their phase group. | PRD REQ-GROUP-002 |
| `ResplitKeepsUnits` | A re-split keeps each person with their track and keeps the group sizes. | D-012, D-044 |
| `TypeOK` | Variables have the expected shape. | model hygiene |

Reveal properties:

| Property | Meaning | Requirement |
|---|---|---|
| `NoRevealBeforeHostAction` | The reveal is not published before the one-shot host command. | PRD REQ-REVEAL-001 |
| `NoRevealWithActiveAssignments` | The reveal is not published while an assignment is active. | PRD REQ-REVEAL-001 |
| `NoBlockedPressPublishes` | A publish requires a host press whose eligibility snapshot was true. A blocked press is rejected and consumed. | PRD REQ-REVEAL-001 |
| `NoIdentityBeforeReveal` | Before the gate, the participant projection has no seed owner, title, or comment fact in any mode. It has no editor assignment fact in hidden mode. An open schedule can show the editor assignment (D-045). | PRD REQ-ANON-001, REQ-ANON-004 |
| `StreamSafeDefault` | Stream-safe is on at Init. While it is on, the presenter has no identity or assignment fact. It turns off only after host confirmation, before or after publish. | PRD REQ-ANON-007, REQ-REVEAL-003 |
| `PublishedImpliesPlanComplete` | In rounds mode, a reveal is published only after the plan is complete. | PRD REQ-REVEAL-001 |
| `PublishedImpliesQueueDone` | In queue mode, a reveal is published only after every turn is resolved and the queue is stopped or finished (D-124, D-125). | PRD REQ-REVEAL-001 |
| `PublishedImpliesRoundsClosed` | The reveal closes every open round (D-128). | D-128 |
| `ArtBeforeAlbum` | The album art is posted before the album (D-137). | D-137 |
| `ArtPostedOnlyAfterReveal` | The album art is posted only by the reveal (D-137). | D-137 |
| `ArtPostedImpliesUploaded` | The posted art is the one the host uploaded (D-137). | D-137 |
| `NoArtChangeAfterReveal` | The album art cannot change after the reveal (D-137). | D-137 |
| `PublishedImpliesAlbumPosted` | A publish posts the album (D-137). | D-137 |
| `TypeOK` | Variables have the expected shape. | model hygiene |

The reveal model has a rounds config and a queue config
(`SwapRevealQueuePR.cfg`). The queue config turns on `QueueMode`, so
`CompletePlan` is disabled and `StopQueue` and `FinishQueue` open the gate.
The reveal mutation set has one queue mutation: a publish that ignores the
queue's finish condition.

Queue properties:

| Property | Meaning | Requirement |
|---|---|---|
| `NoRepeat` | A seen pair is never offered again. A claim and a skip after a claim are seen. A pre-claim skip is not. | PRD REQ-SCHED-001, REQ-ASYNC-006 |
| `NoOwnOffer` | The queue never offers the seed owner their own track. Classic custody is outside this model. | PRD REQ-SCHED-001 |
| `AtMostOneOfferPerTrack` | A track has at most one open offer, including across waves. | PRD REQ-SCHED-003, REQ-ASYNC-006 |
| `AtMostOneOfferPerPerson` | A participant has at most one open offer. | PRD REQ-SCHED-003, REQ-ASYNC-006 |
| `AtMostOneActivePerPerson` | A participant has at most one open offer or claimed track. | PRD REQ-SCHED-003 |
| `AtMostOneClaimPerTrack` | A track has at most one claimant. | PRD REQ-SCHED-003 |
| `ClaimsWithinCap` | A participant sees at most the per-participant claim target. | PRD REQ-ASYNC-004 |
| `ReadyGate` | An offer is created only for a Ready participant. A later pause does not close an existing offer. | PRD REQ-ASYNC-006 |
| `EligibilityGate` | An offer goes only to an Active Participant. A left participant and a fill-in are not eligible. | PRD REQ-ASYNC-006 |
| `NoPausedWave` | A wave creates offers only while the event is Active. | `queue.feature` |
| `ClaimWithinWindow` | A claim occurs no later than the claim deadline. | PRD REQ-ASYNC-002 |
| `LastResortOnlyNeeded` | An expired pair returns only when no other eligible person can take the track. | PRD REQ-ASYNC-006, D-118 |
| `NoExpiryPause` | Only a person's own pause makes them not ready. An expiry never pauses anyone. | PRD REQ-ASYNC-006, D-117 |
| `TypeOK` | Variables have the expected shape. | model hygiene |

Inbound properties:

| Property | Meaning | Requirement |
|---|---|---|
| `ExactlyOnce` | The app processes each message at most once. | PRD REQ-DELIVERY-002 |
| `OnTimeAccepted` | A message sent before the deadline is never rejected as late. | `deadlines_and_extensions.feature` |
| `CursorSafe` | The cursor never passes a message that the app did not process. | `ops.feature` |
| `NoPenaltyForOutage` | No expiry at a deadline inside an outage, also while the welcome-back card waits, and no expiry before the backfill. | `deadlines_and_extensions.feature`, D-054 |
| `DeadlineOnlyByHost` | Only a host extension moves a deadline. | D-054, AGENTS invariant 5 |
| `NoLostMessage` | Every sent message is processed at last (liveness). | `ops.feature` |
| `TypeOK` | Variables have the expected shape. | model hygiene |

Guidance properties:

| Property | Meaning | Requirement |
|---|---|---|
| `TaskAnnounced` | When the state expects a task from a participant, the last message names the task. | MSW-176, `ai-rules/UX.md` |
| `NoDeadEnd` | That message offers an action that resolves the task, and the engine accepts it. | MSW-176, D-079 |
| `HostTaskAnnounced` | Every open host decision sent a host alert, and the next-action card names the expected host task. | MSW-176, AGENTS invariant 5 |
| `HostNoDeadEnd` | Every decision card and the next-action card offer an action that resolves the task, and the engine accepts it. | MSW-176, D-079 |
| `RefusalAlerted` | Every open seed refusal sent a host alert. | MSW-258 |
| `RefusalCleared` | A seed refusal alert exists only while the person still waits for a seed. | MSW-258 |
| `TypeOK` | Variables have the expected shape. | model hygiene |

Co-host properties (`SwapCoHost.tla`, MSW-117 and MSW-266):

| Property | Meaning | Requirement |
|---|---|---|
| `NoCoHostReveal` | A co-host never reveals the album. | D-059, AGENTS invariant 3 |
| `NoCoHostDelete` | A co-host never deletes the event. | D-059 |
| `NoRevokedAction` | A revoked person never records a decision. | MSW-117 |
| `AuditNamesActor` | Every audit row names the actor and the role. | D-059 |
| `NoDeciderNamed` | A participant never learns who decided. | MSW-117 |
| `AtMostOneCardPerDecision` | One decision sends at most one card per co-host. | MSW-266 |
| `NoCardForDecided` | A decision the host took leaves no live card. | MSW-266 |
| `NoCardActionByRevoked` | A revoked co-host never records a card decision. | MSW-266 |
| `TypeOK` | Variables have the expected shape. | model hygiene |

`SwapCoHostPR.cfg` uses one host and one other person, two decisions, and four
ticks. The earlier three-person bound made the card state 27 million states; the
two-person bound covers both roles and keeps the run at 144,144 distinct states
in 2–3 seconds. The mutation set must also break the three card invariants:

```bash
run_cohost_mutation "a second card is sent for one decision" "AtMostOneCardPerDecision" \
  '    /\ cards[p, d] = 0' '    /\ TRUE'
run_cohost_mutation "a host decision leaves the card live" "NoCardForDecided" \
  '    /\ cards'"'"' = [p \in People, other \in Decisions |-> IF other = d THEN 0 ELSE cards[p, other]]' \
  '    /\ cards'"'"' = cards'
run_cohost_mutation "a revoked co-host uses a card" "NoCardActionByRevoked" \
  '    /\ IF status[p] = "cohost"' '    /\ IF TRUE'
```

All three are detected when the fragment is applied to a copy of
`SwapCoHost.tla` and TLC runs with only the named invariant (checked on
2026-12-01). The lines belong in `scripts/formal/check.sh` next to the existing
`run_cohost_mutation` entries.

Every checked property has a mutation that makes TLC report that same
invariant. `OneTrackPerPerson` is kept as an implied reader property and is
covered by `AtMostOneActivePerPerson`. The script rejects parse errors and
unrelated failures. `scripts/formal/check.sh` runs every model and every
mutation set.

The schedule mutation set breaks `TypeOK`, `CompleteRounds` (the seed round and
the exchange matching), `NoRepeat`, `NoOwnTrack`, `NoSeenRepeat`,
`GroupContainment`, and `SealedPlanComplete`. The reveal mutation set breaks `TypeOK`,
`NoRevealBeforeHostAction`, `NoRevealWithActiveAssignments`,
`NoIdentityBeforeReveal` (a hidden-mode assignment leak, open-mode owner, title,
and comment leaks, and a seed owner as an open assignment),
`StreamSafeDefault` (default off, an unconfirmed disable, and a full presenter),
`NoBlockedPressPublishes`, and `PublishedImpliesPlanComplete`. The queue
reveal mutation breaks `PublishedImpliesQueueDone` (a publish that ignores the
stopped or finished queue). The queue
mutation set breaks `NoExpiryPause`, `ReadyGate`, `ClaimWithinWindow`,
`LastResortOnlyNeeded`, `NoPausedWave`, `ClaimsWithinCap`,
`AtMostOneOfferPerPerson`, `AtMostOneOfferPerTrack`,
`AtMostOneActivePerPerson`, `AtMostOneClaimPerTrack`, `NoRepeat`,
`EligibilityGate`, and `NoOwnOffer`. The fill-in set adds 29 distinct mutations. The delivery set also
breaks `NoDuplicateDelivery` (a send that ignores the nonce), `NoLostEffect`
under a crash (a crash that drops in-flight rows), and the liveness property
`EventuallyTerminal` (a spec without fairness). The gate detects 167 mutations
in total.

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
| `SwapClaim` | `Offer`, `Claim`, `Expire`, `SkipBefore`, `Submit`, `SkipAfter` (`AutoSkip` has no trace step yet) | `OpenRound`, `Claim`, `Expire`, `SkipBefore`, `Submit`, `SkipAfter` |
| `SwapSchedule` | `AssignRound`, `Seal` | `AssignPlan`, `Seal` |
| `SwapReveal` | `Claim`, `Resolve`, `CompletePlan`, `VerifyCommitment`, `HostPress`, `Publish` | `OpenRound`, `Resolve`, `CompletePlan`, `VerifyCommitment`, `HostPress`, `Publish` |

The whole event is one deterministic scenario with four participants and three
exchange rounds. The default profile cycle covers all six claim actions. The
harness refuses a partial plan, a fallback phase, a group count above one, a
different last-round window, and a re-offer policy other than `never`.

**Trusted gap.** The checker is a hand transcription. A wrong transcription can
accept a bad trace. TLC still checks the models. The self-test removes the
invariant check and requires the gate to fail. Three model mutations also make
a golden trace fail. Delivery, fill-in, leave, restore, the queue, group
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
| `delivered[e]` | the number of messages that Discord stored for the row; the row nonce keeps it at most 1 |
| `sent` | `delivered[e] > 0` |
| `inflight` | a send whose response the worker has not recorded |
| `up`, `crashes` | the app process; a crash keeps the SQLite rows |
| `acked` | `deliveries.status = 'sent'` |
| `failed` | `deliveries.status = 'failed'` |
| `alerted` | a committed `audit_log` row `delivery.failed` |
| `Key[e]` | `deliveries.id` (the dedupe key) |
| `plan[r][t]` | a plan assignment row for exchange round `r-2`; R1 seeds from `tracks.owner_id` |
| `Owner[t]` | `tracks.owner_id` |
| `GroupOf[p]` | the plan group shape |
| `PhaseOf(r)`, `Cadence` | the plan phase windows |
| `FallbackPhases` | phases with `GroupPhase.global_pool = true` |
| `Rotation` | `EventSettings::rotation` and `GroupRotation` in `SwapRotation.tla` |
| `RoundKind` | `event_rounds.kind` |
| `eventState` | `events.state` (`Active`, `Paused`, `Reveal`) |
| `hostAction`, `hostCommand`, `hostEligible` | the host reveal command; `hostCommand` is the one-shot token, `hostEligible` is the press-time eligibility snapshot, `hostAction` is the successful command history, and the audit row is written only after a successful publish. A blocked press is rejected and consumed; the host must press again. |
| `active` | active `assignments` rows |
| `planComplete`, `commitmentVerified` | `PlanNotFinished` and `verify_plan_commitment` |
| `projection` | the participant-facing reveal payload; the open schedule includes assignment facts (D-045) |
| `presenter` | the presenter window projection |
| `streamSafe`, `confirmed` | the presenter stream-safe switch and its confirmation dialog |
| `planned`, `fill` | a planned or fill-in `assignments` row; `assignments.status` |
| `chain` | a `fill_in_chains` row (flow, offers, tried, status) |
| `membership[p]` | `participants.membership` |
| `extra_used`, `budget_used` | submitted planned, tier-1, and tier-2 `assignments` rows |
| `restore_status`, `restore_at`, `restore_answer_at` | a `restore_requests` row |
| `restored_round` | the round in which a restore completes |
| `offered`, `claimed`, `seen`, `expired` | the `assignments` status rows, the `seen_pairs` primary key, and the `expired_pairs` primary key |
| `due[t][p]` | `assignments.claim_deadline_at` in UTC seconds |
| `claim_at[t][p]` | `assignments.claimed_at` |
| `pair_cool[t][p]`, `cooldown[p]` | `expired_pairs.cooldown_until` and `participant_expiry_state.cooldown_until` |
| `strikes[p]` | `participant_expiry_state.strikes` |
| `readiness[p]` | `participants.readiness` (`Ready`, `Paused`) |
| `Left`, `FillIns` | `participants.membership` and `participants.role` |
| `policy` | `reoffer_after_expiry` (`never`, `after_cooldown`, `last_resort`) |
| `now` | injected clock value |
| `bad_ready_offer`, `bad_paused_wave`, `bad_last_resort` | offer-time gate violations; no product column |

The `banned` set is the expired-pair rule under `reoffer_after_expiry = never`.
`SwapClaim.tla` models that default setting only. `SwapQueue.tla` models the
queue `never`, `after_cooldown`, and `last_resort` rules. The host-decides
option is not modeled. `expired_pairs` stores the backing rows (MSW-085). The
engine has regression tests for the host-decides option.

## Gaps

`SwapQueue.tla` models the queue. It covers the Ready gate, the claim
window including the early-expiry guard `now >= due`, the expiry ban and
cooldown, pause/resume, the re-offer policy (`never`, `after_cooldown`,
`last_resort`), the per-participant claim target, one release wave, and the
fill-in exclusion. It does not model the diversity
preference, the hash tie-break, the release waves, wall-clock time, DST, the
claim reminder, the non-default expiry presets (`cooldown_only`,
`host_review`, `none`), the host-decides re-offer, or the coverage report.

The model includes the transitions behind these scenarios: "An expiry returns
the track without a seen mark", "The Ready gate prevents a loop", "The second
expiry pauses the participant and alerts the host", "A resume resets the
expiry strikes", "The queue skips a participant in cooldown and reports why",
"An expired pair can return after the cooldown", "The last-resort rule uses the
pair only when nobody else can take it", "The default re-offer rule never
returns an expired pair", and the pause half of "The host starts and stops the
queue explicitly". The exact behaviour of the early expiry, the second-expiry
pause, the resume reset, and the cooldown-skip reporting is covered by the Rust
tests; the model checks the queue safety invariants, not the audit or report
text.

The model abstracts wave selection to any injective assignment from eligible
participants to eligible tracks. The real `choose_queue_offers` uses a
deterministic hash and a maximum matching. Every real choice is modeled modulo
the known gaps, the hash ranking, and the diversity preference. Safety over
every modelled wave therefore covers the real wave except for the known gaps
below. The queue admits role Participant only, so a fill-in is not
eligible; the classic fill-in flows are out of scope. The model does not
require a bijection between participants and tracks; a participant can own no
track. The participant and track sets are finite. The model does not prove a
property for an unbounded roster. It does not model the edit deadline or the
overdue state, the final or retired track states, the host deadline decisions,
or the leave transition; a left participant is a constant. The claim window
and the cooldown are symbolic ticks, not wall-clock durations. It counts a
claim and a skip after a claim toward the claim target, as the engine's
`claims_by_person` does. `OtherCanTake` follows the engine's base candidate
rule, which excludes a person at the claim target. `ClaimsWithinCap` records
REQ-ASYNC-004; `dispatch_queue_wave_in` enforces it (MSW-153).

The model treats one wave as one atomic step. The engine matches this:
`dispatch_queue_wave_in` reads every input after BEGIN IMMEDIATE, in the
transaction that inserts the offers (MSW-156).

The model fixes the claim window and claim target to one constant for the
event. The engine can edit these settings mid-event; a mid-event change is not
modeled. The model starts after the start gate: it does not check the
`people == tracks` and `claims < tracks` preconditions of `start_queue_event`.
`expire_offer` is test/sim-only and has a check-then-update between its status
read and the transaction; the production expiry path in `tick_deadlines` reads
inside the transaction, and the model follows the production path.

The queue Gherkin scenarios and Rust tests are the evidence for the excluded
parts. Do not claim formal coverage for the diversity preference, the release
waves, DST, reminders, the non-default expiry presets, the host-decides
re-offer, or the coverage report.

The schedule model assumes strict participation. Flexible handoff caps, away
ranges, fill-ins, bench states, and manual edits are outside the schedule
model's bound. `SwapFillIn.tla` covers the fill-in rules.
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
attempts × 1 crash with 1,801 distinct states. The delivery nightly model is 4
effects × 3 attempts × 2 crashes with 75,330 distinct states. Both also check
the liveness property.

The schedule PR model is 4 participants × 4 tracks × 3 exchange rounds with 82
distinct states. The schedule mutation model, with its one seen pair, has 581
distinct states. The grouped PR model is 4 participants × 4 tracks, 2 groups
of 2, and 2 exchange rounds, with 10 distinct states. The schedule nightly model
is 6 participants × 6 tracks, 2 groups of 3, and 4 exchange rounds, with 1,445
distinct states and a 2-second runtime.

The reveal PR model is 2 participants × 2 tracks with a hidden schedule and
867 distinct states. The reveal nightly model is 3 participants × 3 tracks
with an open schedule and 27,651 distinct states; both finish in about one
second.

The queue PR model is 2 participants × 2 tracks with 87,712 distinct states
(539,685 generated) and finishes in about two seconds on 4 workers. The queue
nightly model is 3 participants × 2 tracks with 3,413,280 distinct states
(22,996,901 generated) and finishes in 1 minute 4 seconds on 4 workers. The
full PR script, with all models and 167 mutations, finishes in 3 minutes 48
seconds on a 4-core runner. The full nightly script finishes in 15 minutes 4
seconds on 4 cores.

Do not raise the bounds in a PR without measuring the state count and the
runtime.

The fill-in model (`SwapFillIn.tla`) keeps one live planned offer per exchange
round and at most one active fill-in offer. It keeps terminal planned and fill
records, so the submitted and skipped branches of `NoRepeat` and
`ClaimBeforeEdit` are reachable. It checks the two tiers, the offer lifecycle,
the three window types, the auto-chain budget, the host list bound, the
leave/restore rules, and the classic hole rule (D-052). An auto-chain starts
only from a stranded assignment, because `on_slot_stranded` is the only entry
point. A gap is a planned cell with no offer: the plan gives it to no one, the
planned person left before the round opened, or the pair is already seen. A gap
can only be host-listed or host-appointed. A hole is a planned cell of a person
in `Unavailable`: the person is paused, has no seed, or is at the claim cap.
The round opens for everyone else, the cell gets a `skipped_before_claim`
record, and the record starts the same fill-in flow as a stranded assignment.
The record does not mark the pair seen, so a hole never consumes the round for
the absent person. A leaver is still a gap with no record, because D-051 keeps
a leaver's planned turn out of the assignment table.

| Run | Bound | Distinct states | Runtime (4 workers) |
|---|---|---|---|
| Fill-in PR (tiers) | 3 participants × 3 tracks × 1 round, positive windows, no tick | 659,434 | 34–48 s |
| Fill-in leave PR | 2 participants × 2 tracks × 2 rounds, 1 tick, zero windows | 1,017,285 | 45–58 s |
| Fill-in nightly | 2 participants × 2 tracks × 2 rounds, 3 ticks, positive windows, restore window 2 | 11,727,663 | 8m 28s–10m 31s |
| Hole PR | 2 participants × 2 tracks × 1 round, zero windows, no tick | 854 | <1 s |
| Fill-in mutations | tier, leave, owner, and hole mutation configs | 31 named mutations, all detected | 52 s |

The tier PR model uses `RoundWindow = 1`, `FillInClaimWindow = 1`,
`FillInEditWindow = 1`, and `HostDue = 2` ticks. A planned turn uses the round
deadline for the claim and the edit due time. A chain or host-list offer uses
the claim window, and its edit window starts at the claim. A host appointment
uses the host-set due time for the claim and the edit due time, and a claim
keeps it. The leave PR model scales the windows to zero to keep time
progression small. The nightly model uses `1, 1, 2, 2` ticks and
`RestoreWindow = 2`. `RestoreWindow` is the scaled form of the engine's
seven-day `RESTORE_REQUEST_SECS` constant. The clock is logical; a tick is not
a second.
The full nightly gate, including every nightly model, finishes in 14 minutes 0
seconds to 15 minutes 4 seconds at 4 workers.

The model keeps one planned offer per exchange round and one active fill-in
offer at a time. The plan can give one person several turns in the first
round; the model records an earlier completed planned turn as `InitialSeen`
and `InitialFinished`. That turn is seen, counts toward the handoff budget, and
resolves its track. The model does not track the other planned offers in that
round. It keeps one outstanding restore invitation, not a queue.

Abstractions not modeled: the per-person handoff cap and readiness (the model
uses one `HandoffCap` and treats every participant as ready); flow selection
from settings; ranking by fewest edits and a stable hash (any eligible person
can be chosen); the tier-1 role and owner relation beyond the offered track;
and the full `CanPlan` preconditions (readiness, plan generation, and seen
ledger upgrades). `RoundWindow` stands for both the round window and the
final-round window. The model keeps one chain at a time; the engine can have one
active chain per slot. The host due time is a fixed `HostDue` value; the engine
defaults to the later of the round deadline and the fill-in window from now and
accepts a host-set due up to 14 days. The model submits only from a claimed
record; the engine can resubmit a submitted turn and has an overdue state. The
default `ReofferAfterExpiry::Never` is modeled; the other three policies are
outside the bound. The model also abstracts quiet hours, Discord, SQLite, files,
delivery, the participant projection, and real time. It does not model plan
generation, the seed round, deadline extension, schedule-review voiding, or
delivery cancellation on leave. It checks safety, not liveness or trace
conformance (MSW-106).

The fill-in properties are:

| Property | Meaning |
|---|---|
| `NoRepeat` | A seen pair is never offered again. |
| `NoExpiredReoffer` | Under `ReofferAfterExpiry::Never`, an expired fill-in pair is never offered again. |
| `NoOwnTrack` | A participant is never offered their own track. |
| `NoHoleSeen` | A hole never marks the pair seen: the absent person never received the track (D-052). |
| `Tier1BeforeTier2` | The first chain offer is tier 1 whenever a tier-1 person is eligible at that moment. |
| `Tier2OnlyNoTier1` | A tier-2 offer is made only when no tier-1 person is eligible. The `tier1_open` fact records the eligibility check for the auto, host-list, and host-appoint flows. |
| `OneExtraPerRound` | A person never takes two tier-2 turns in one round. An offered tier-2 turn is not for a pair that already took an extra turn. |
| `ExtraTurnOutsideBudget` | The handoff budget counts planned and tier-1 turns only. |
| `ClaimBeforeEdit` | A claim is inside the claim window. A planned claim keeps the round deadline, a chain or host-list claim starts the edit window, and a host appointment keeps the host-set due time. |
| `SubmitBeforeDue` | A submitted turn ends no later than its edit due time. |
| `RestoreExpiry` | A restore confirm or decline is inside the invitation window, and an expiry is after it. |
| `NoFutureAfterLeave` | A leaver's planned turn becomes a gap, no active offer points at a leaver, and a restored person starts in a later round. |
| `NoAutoAdvance` | Only a host action opens a round. |
| `AutoChainFromStranded` | An auto-chain starts only from a stranded assignment, never from a gap. |
| `HostListScanned` | An exhausted host list offered or marked every entry that is not eligible now. A tier-2 entry can stay untried while a tier-1 person is eligible. |
| `ChainBudget` | An auto-chain makes at most three offers, a host list at most one per entry, and an exhausted chain opens a host decision only from a stranded assignment. |
| `TypeOK` | Variables have the expected shape. |

The mutation set makes TLC report each named invariant. A parse error is not a
detected mutation. `scripts/formal/check.sh` runs the tier PR model, the leave
PR model, and 29 mutations in PR mode, and the nightly model in nightly mode.
The 29 mutations are distinct; the earlier count of 12 entries was 11 distinct
mutations because two entries replaced the same auto-chain guard.
`specs/tla/mapping.json` maps `SwapFillIn` to the fill-in, chain, leave, and
engine paths.

## Commands

```bash
scripts/formal/check.sh                 # every PR model and mutation set
scripts/formal/check.sh nightly         # every nightly model
TLA_WORKERS=4 scripts/formal/check.sh   # match the 4-core CI runner
node scripts/formal/changed.mjs origin/main   # does this branch touch a model?
scripts/trace-check.sh                  # replay the golden traces and self-test
scripts/trace-check.sh --emit           # regenerate the golden traces first
cargo test -p swap-sim --test trace     # emitter determinism and golden lock
node scripts/formal/changed.mjs --trace origin/main   # does this branch touch the trace scope?
```

`scripts/formal/check.sh` downloads the mirrored TLA+ 1.8.0 asset and verifies
its SHA-256 pin. The pin and update procedure are in `docs/FORMAL_METHODS.md`.
