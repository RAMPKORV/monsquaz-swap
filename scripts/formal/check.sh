#!/usr/bin/env bash
# Reproducible formal checks. The TLA+ jar is downloaded with a pinned
# checksum and is never committed.
set -euo pipefail
cd "$(dirname "$0")/../.."

TLA_VERSION="v1.8.0"
# D-062: download from our own release asset, not the mutable upstream asset.
# Provenance: https://github.com/tlaplus/tlaplus/releases/download/v1.8.0/tla2tools.jar
# (upstream build of 2026-11-28, GitHub digest sha256:df7cef5d...).
# The update procedure is in docs/FORMAL_METHODS.md, section "Tools".
TLA_SHA256="df7cef5d37bcca879817424c001696e07fd094d68a72690449af3045fd972469"
TLA_URL="https://github.com/RAMPKORV/monsquaz-swap/releases/download/tools-tla2tools-1.8.0/tla2tools.jar"
TLA_JAR="target/formal/tla2tools.jar"
MODE="${1:-pr}"
TLA_WORKERS="${TLA_WORKERS:-auto}"
# Liveness checking on the deep nightly models needs more than the default
# heap (the two-hour run died with java.lang.OutOfMemoryError). Callers can
# override the limit.
TLA_JAVA_OPTS="${TLA_JAVA_OPTS:--Xmx8g}"

mkdir -p target/formal
if [ ! -f "$TLA_JAR" ] || ! echo "${TLA_SHA256}  ${TLA_JAR}" | sha256sum -c - >/dev/null 2>&1; then
  echo "downloading TLA+ ${TLA_VERSION}"
  curl -fsSL -o "$TLA_JAR.tmp" "$TLA_URL"
  echo "${TLA_SHA256}  ${TLA_JAR}.tmp" | sha256sum -c -
  mv "$TLA_JAR.tmp" "$TLA_JAR"
fi

run_tlc() {
  local config="$1"
  local module="$2"
  # shellcheck disable=SC2086
java -XX:+UseParallelGC $TLA_JAVA_OPTS -cp "$TLA_JAR" tlc2.TLC \
    -workers "$TLA_WORKERS" -config "$config" "$module"
}

# Replace one source fragment and require TLC to report the named invariant.
# A parse error or an unrelated failure is not a detected mutation. The
# temporary config checks only the named invariant, so a mutation that trips
# several properties is still counted for the intended one. State exploration
# order varies with the worker count; without this isolation, a mutation could
# report a different invariant and fail the gate.
# The optional eighth argument lists extra helper modules to copy.
# MUTATION_KIND=PROPERTY checks a temporal property instead of an invariant.
run_named_mutation() {
  local label="$1"
  local expected="$2"
  local source="$3"
  local config="$4"
  local module="$5"
  local old="$6"
  local new="$7"
  local helpers="${8:-}"
  local kind="${MUTATION_KIND:-INVARIANT}"
  local violation="Invariant $expected is violated"
  if [ "$kind" = "PROPERTY" ]; then
    violation="Temporal property $expected was violated"
  fi
  local work
  work="$(mktemp -d)"
  python3 - "$old" "$new" "$source" "$work/$(basename "$source")" <<'PY'
import pathlib
import sys

old = sys.argv[1]
new = sys.argv[2]
source = pathlib.Path(sys.argv[3]).read_text()
if old not in source:
    raise SystemExit(f"mutation pattern not found: {old}")
pathlib.Path(sys.argv[4]).write_text(source.replace(old, new, 1))
PY
  cp "$module" "$work/$(basename "$module")"
  for helper in $helpers; do
    cp "$helper" "$work/$(basename "$helper")"
  done
  grep -v -e '^INVARIANT ' -e '^PROPERTY ' "$config" >"$work/$(basename "$config")"
  echo "${kind} ${expected}" >>"$work/$(basename "$config")"
  if # shellcheck disable=SC2086
java -XX:+UseParallelGC $TLA_JAVA_OPTS -cp "$TLA_JAR" tlc2.TLC \
      -workers "$TLA_WORKERS" -config "$work/$(basename "$config")" "$work/$(basename "$module")" \
      >"$work/tlc.log" 2>&1; then
    echo "mutation '$label' did not fail" >&2
    cat "$work/tlc.log" >&2
    rm -rf "$work"
    return 1
  fi
  if ! grep -q "$violation" "$work/tlc.log"; then
    echo "mutation '$label' failed without violating $expected" >&2
    cat "$work/tlc.log" >&2
    rm -rf "$work"
    return 1
  fi
  echo "mutation detected: $label ($expected)"
  rm -rf "$work"
}

run_claim_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapClaim.tla \
    specs/tla/SwapClaimMutation.cfg \
    specs/tla/SwapClaimNightly.tla \
    "$3" "$4"
}

run_delivery_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapDelivery.tla \
    specs/tla/SwapDeliveryMutation.cfg \
    specs/tla/SwapDeliveryMutation.tla \
    "$3" "$4"
}

run_schedule_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapSchedule.tla \
    specs/tla/SwapScheduleMutation.cfg \
    specs/tla/SwapScheduleMutation.tla \
    "$3" "$4"
}

run_rotation_mutation() {
  run_named_mutation "$2" "$3" \
    specs/tla/SwapRotation.tla \
    "$1" \
    specs/tla/SwapRotationPR.tla \
    "$4" "$5"
}

run_reveal_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapReveal.tla \
    specs/tla/SwapRevealMutation.cfg \
    specs/tla/SwapRevealMutation.tla \
    "$3" "$4"
}

run_reveal_open_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapReveal.tla \
    specs/tla/SwapRevealOpenMutation.cfg \
    specs/tla/SwapRevealMutation.tla \
    "$3" "$4"
}

run_reveal_queue_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapReveal.tla \
    specs/tla/SwapRevealQueuePR.cfg \
    specs/tla/SwapRevealQueuePR.tla \
    "$3" "$4"
}

run_fill_in_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapFillIn.tla \
    specs/tla/SwapFillInMutation.cfg \
    specs/tla/SwapFillInMutation.tla \
    "$3" "$4" \
    "specs/tla/SwapFillInPR.tla"
}

run_fill_in_leave_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapFillIn.tla \
    specs/tla/SwapFillInLeaveMutation.cfg \
    specs/tla/SwapFillInLeaveMutation.tla \
    "$3" "$4" \
    "specs/tla/SwapFillInLeave.tla"
}

run_fill_in_owner_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapFillIn.tla \
    specs/tla/SwapFillInOwnerMutation.cfg \
    specs/tla/SwapFillInOwnerMutation.tla \
    "$3" "$4" \
    "specs/tla/SwapFillInOwner.tla"
}

run_writer_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapWriter.tla \
    specs/tla/SwapWriterMutation.cfg \
    specs/tla/SwapWriterMutation.tla \
    "$3" "$4"
}

run_link_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapLink.tla \
    specs/tla/SwapLinkMutation.cfg \
    specs/tla/SwapLinkPR.tla \
    "$3" "$4"
}

run_queue_mutation_in() {
  local config="$1"
  shift
  run_named_mutation "$1" "$2" \
    specs/tla/SwapQueue.tla \
    "$config" \
    specs/tla/SwapQueueMutation.tla \
    "$3" "$4"
}

run_queue_mutation() {
  run_queue_mutation_in specs/tla/SwapQueueMutation.cfg "$@"
}

# Like run_named_mutation, for a temporal property. The temporary config
# keeps the specification and checks only the named property.
run_named_property_mutation() {
  local label="$1"
  local expected="$2"
  local source="$3"
  local config="$4"
  local module="$5"
  local old="$6"
  local new="$7"
  local work
  work="$(mktemp -d)"
  python3 - "$old" "$new" "$source" "$work/$(basename "$source")" <<'PY'
import pathlib
import sys

old = sys.argv[1]
new = sys.argv[2]
source = pathlib.Path(sys.argv[3]).read_text()
if old not in source:
    raise SystemExit(f"mutation pattern not found: {old}")
pathlib.Path(sys.argv[4]).write_text(source.replace(old, new, 1))
PY
  cp "$module" "$work/$(basename "$module")"
  grep -v -e '^INVARIANT ' -e '^PROPERTY ' "$config" >"$work/$(basename "$config")"
  echo "PROPERTY ${expected}" >>"$work/$(basename "$config")"
  if # shellcheck disable=SC2086
java -XX:+UseParallelGC $TLA_JAVA_OPTS -cp "$TLA_JAR" tlc2.TLC \
      -workers "$TLA_WORKERS" -config "$work/$(basename "$config")" "$work/$(basename "$module")" \
      >"$work/tlc.log" 2>&1; then
    echo "mutation '$label' did not fail" >&2
    cat "$work/tlc.log" >&2
    rm -rf "$work"
    return 1
  fi
  if ! grep -q "Temporal property $expected was violated" "$work/tlc.log"; then
    echo "mutation '$label' failed without violating $expected" >&2
    cat "$work/tlc.log" >&2
    rm -rf "$work"
    return 1
  fi
  echo "mutation detected: $label ($expected)"
  rm -rf "$work"
}

run_inbound_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapInbound.tla \
    specs/tla/SwapInboundMutation.cfg \
    specs/tla/SwapInboundMutation.tla \
    "$3" "$4"
}

run_inbound_property_mutation() {
  run_named_property_mutation "$1" "$2" \
    specs/tla/SwapInbound.tla \
    specs/tla/SwapInboundMutation.cfg \
    specs/tla/SwapInboundMutation.tla \
    "$3" "$4"
}

run_guidance_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapGuidance.tla \
    specs/tla/SwapGuidanceMutation.cfg \
    specs/tla/SwapGuidanceMutation.tla \
    "$3" "$4"
}

# A reachability witness: TLC must report the named "Never..." invariant as
# violated, so the guarded state is reachable and the properties that read it
# are not vacuous.
run_guidance_witness() {
  local witness="$1"
  local work
  work="$(mktemp -d)"
  cp specs/tla/SwapGuidance.tla specs/tla/SwapGuidanceMutation.tla "$work/"
  grep -v '^INVARIANT ' specs/tla/SwapGuidanceMutation.cfg >"$work/SwapGuidanceMutation.cfg"
  echo "INVARIANT ${witness}" >>"$work/SwapGuidanceMutation.cfg"
  if # shellcheck disable=SC2086
java -XX:+UseParallelGC $TLA_JAVA_OPTS -cp "$TLA_JAR" tlc2.TLC -workers "$TLA_WORKERS" \
      -config "$work/SwapGuidanceMutation.cfg" "$work/SwapGuidanceMutation.tla" \
      >"$work/tlc.log" 2>&1 || ! grep -q "Invariant $witness is violated" "$work/tlc.log"; then
    echo "witness '$witness' is not reachable" >&2
    cat "$work/tlc.log" >&2
    rm -rf "$work"
    return 1
  fi
  echo "witness reached: $witness"
  rm -rf "$work"
}

echo "TLA+ PR model"
run_tlc specs/tla/SwapClaimPR.cfg specs/tla/SwapClaimPR.tla
run_claim_mutation "clock leaves the natural numbers" "TypeOK" "now' = now + 1" "now' = -1"
run_claim_mutation "offer allows own track" "NoOwnOffer" '/\ p /= Owner[t]' '/\ TRUE'
run_claim_mutation "claim skips the offer guard" "NoOwnTrack" \
  '/\ phase[t][p] = "offered"' '/\ TRUE'
run_claim_mutation "offer allows two people for one track" "AtMostOneOfferPerTrack" \
  '/\ \A other \in Participants : phase[t][other] /= "offered"' '/\ TRUE'
run_claim_mutation "offer allows two tracks for one person" "AtMostOneOfferPerPerson" \
  '/\ \A other \in Tracks : phase[other][p] /= "offered"' '/\ TRUE'
run_claim_mutation "offer ignores the holder guard" "AtMostOneActivePerPerson" \
  '/\ \A other \in Tracks : holder[other] /= p' '/\ TRUE'
run_claim_mutation "claim leaves a seen pair offered" "NoRepeat" \
  '[phase[t] EXCEPT ![p] = "claimed"]' '[phase[t] EXCEPT ![p] = "offered"]'
run_claim_mutation "expiry keeps a banned pair offered" "NoExpiredReoffer" \
  '[phase[t] EXCEPT ![p] = "idle"]' '[phase[t] EXCEPT ![p] = "offered"]'
# MSW-201: the host fallback may not resolve a turn without a claim, and it
# must release the track.
run_claim_mutation "host add skips the claim" "ActiveWasSeen" \
  '/\ phase[t][p] \in {"claimed", "overdue"}' '/\ phase[t][p] \in {"idle", "claimed", "overdue"}'
run_claim_mutation "host add keeps the holder" "HolderHasTurn" \
  '/\ holder'"'"' = [h \in Tracks |-> IF h = t THEN NoOne ELSE holder[h]]' '/\ holder'"'"' = holder'
# MSW-113: a pause never loses a deadline.
run_claim_mutation "an expiry ignores the pause" "NoExpiryWhilePaused" \
  '    \* A paused event never loses a deadline (MSW-113).
    /\ ~paused' \
  '    /\ TRUE'
# D-117: only the host's opt-in lets the auto-skip resolve a turn.
run_claim_mutation "auto-skip without the opt-in" "NoAutoSkipWithoutOptIn" \
  '    /\ AutoSkipGrace > 0
    /\ autoSkipOn' \
  '    /\ AutoSkipGrace > 0
    /\ TRUE'
# D-126: a pause also freezes the auto-skip.
run_claim_mutation "the auto-skip ignores the pause" "NoAutoSkipWhilePaused" \
  '    /\ AutoSkipGrace > 0
    /\ autoSkipOn
    /\ ~paused' \
  '    /\ AutoSkipGrace > 0
    /\ autoSkipOn
    /\ TRUE'
# Late files are marked, also when the host adds them.
run_claim_mutation "a late file is not marked" "EveryLateFileMarked" \
  '/\ late'"'"' = late \cup {<<t, p>>}' '/\ late'"'"' = late'
# A host miss releases the track.
run_claim_mutation "host miss keeps the holder" "HolderHasTurn" \
  'HostMiss(t, p) ==
    /\ phase[t][p] = "overdue"
    /\ phase'"'"' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder'"'"' = [holder EXCEPT ![t] = NoOne]' \
  'HostMiss(t, p) ==
    /\ phase[t][p] = "overdue"
    /\ phase'"'"' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder'"'"' = holder'

echo "TLA+ claim finishability PR model"
run_tlc specs/tla/SwapClaimFinishPR.cfg specs/tla/SwapClaimFinishPR.tla
run_named_property_mutation "an extension suppresses the next decision" "TurnSettles" \
  specs/tla/SwapClaimFinish.tla \
  specs/tla/SwapClaimFinishMutation.cfg \
  specs/tla/SwapClaimFinishPR.tla \
  '    /\ now >= deadline[t][p]
    /\ <<t, p>> \notin decisions' \
  '    /\ now >= deadline[t][p]
    /\ <<t, p>> \notin decisions
    \* MUTATION HOOK: an extended turn gets no fresh decision.
    /\ <<t, p>> \notin extended'
echo "TLA+ pass opens the round PR model"
run_tlc specs/tla/SwapClaimFinishPassPR.cfg specs/tla/SwapClaimFinishPassPR.tla
run_named_property_mutation "a pass leaves the turn stranded" "PassOpensRound" \
  specs/tla/SwapClaimFinish.tla \
  specs/tla/SwapClaimFinishPassPR.cfg \
  specs/tla/SwapClaimFinishPassPR.tla \
  '    /\ phase[t][p] = "stranded"
    /\ holder[t] = NoOne
    /\ phase'"'"' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]' \
  '    /\ phase[t][p] = "stranded"
    /\ holder[t] = NoOne
    \* MUTATION HOOK: the pass never resolves the stranded turn.
    /\ phase'"'"' = phase'

echo "TLA+ delivery PR model"
run_tlc specs/tla/SwapDeliveryPR.cfg specs/tla/SwapDeliveryPR.tla
run_delivery_mutation "ack an unsent effect" "AckedWereSent" '/\ e \in inflight' '/\ TRUE'
run_delivery_mutation "send an unenqueued effect" "SentWereEnqueued" '/\ e \in pending' '/\ TRUE'
run_delivery_mutation "allow duplicate keys" "UniqueKeys" \
  '/\ \A other \in enqueued : Key[other] /= Key[e]' '/\ TRUE'
run_delivery_mutation "ack drops the effect" "NoLostEffect" \
  "acked' = acked \\cup {e}" "acked' = acked"
run_delivery_mutation "attempt leaves the counter unbounded" "AttemptsBounded" \
  "attempts' = [attempts EXCEPT ![e] = attempts[e] + 1]" \
  "attempts' = [attempts EXCEPT ![e] = MaxAttempts + 1]"
run_delivery_mutation "attempt count leaves the naturals" "TypeOK" \
  "attempts' = [attempts EXCEPT ![e] = attempts[e] + 1]" \
  "attempts' = [attempts EXCEPT ![e] = -1]"
run_delivery_mutation "failure drops the host alert" "FailedWereAlerted" \
  "alerted' = alerted \\cup {e}" \
  "UNCHANGED alerted"
run_delivery_mutation "a retry ignores the nonce" "NoDuplicateDelivery" \
  "IF delivered[e] > 0 THEN delivered[e] ELSE delivered[e] + 1" \
  "delivered[e] + 1"
run_delivery_mutation "a crash drops the in-flight rows" "NoLostEffect" \
  "pending' = pending \\* SQLite keeps every row across a crash." \
  "pending' = pending \\ inflight"
MUTATION_KIND=PROPERTY run_delivery_mutation "the worker is not fair" "EventuallyTerminal" \
  "Spec == Init /\\ [][Next]_vars /\\ Fairness" \
  "Spec == Init /\\ [][Next]_vars"

echo "TLA+ schedule PR model"
run_tlc specs/tla/SwapSchedulePR.cfg specs/tla/SwapSchedulePR.tla
echo "TLA+ grouped schedule PR model"
run_tlc specs/tla/SwapScheduleGroupPR.cfg specs/tla/SwapScheduleGroupPR.tla
run_schedule_mutation "round cursor leaves the domain" "TypeOK" \
  "    /\ nextRound' = nextRound + 1" \
  "    /\ nextRound' = 1"
run_schedule_mutation "the seed round loses a track owner" "CompleteRounds" \
  'THEN [t \in Tracks |-> Owner[t]]' \
  'THEN [t \in Tracks |-> NoOne]'
run_schedule_mutation "an exchange round is not a matching" "CompleteRounds" \
  '    /\ \A p \in Participants : Cardinality({t \in Tracks : f[t] = p}) = 1' \
  '    /\ TRUE'
run_schedule_mutation "a round repeats a seen pair" "NoSeenRepeat" \
  '    /\ \A t \in Tracks : <<f[t], t>> \notin Seen' \
  '    /\ TRUE'
run_schedule_mutation "a pair repeats in a later round" "NoRepeat" \
  '    /\ \A r \in (2 .. (nextRound - 1)), t \in Tracks : plan[r][t] /= f[t]' \
  '    /\ TRUE'
run_schedule_mutation "a participant receives their own track" "NoOwnTrack" \
  '    /\ \A t \in Tracks : f[t] /= Owner[t]' \
  '    /\ TRUE'
run_schedule_mutation "a round ignores group containment" "GroupContainment" \
  '    /\ ((\A t \in Tracks : TrackGroup(t) = TargetGroup(f[t], nextRound))
        \/ PhaseOf(nextRound) \in FallbackPhases)' \
  '    /\ TRUE'
run_schedule_mutation "the plan locks before the last round" "SealedPlanComplete" \
  '    /\ nextRound = RoundCount + 1' \
  '    /\ nextRound <= RoundCount'

echo "TLA+ nested group level PR model"
run_tlc specs/tla/SwapGroupLevelPR.cfg specs/tla/SwapGroupLevelPR.tla
# MSW-071: a nested level that forgets an earlier phase repeats a track.
run_named_mutation "a nested level repeats a track for one person" "NoRepeatAcrossLevels" \
  specs/tla/SwapGroupLevel.tla \
  specs/tla/SwapGroupLevelMutation.cfg \
  specs/tla/SwapGroupLevelPR.tla \
  '    /\ \A r \in (1 .. (nextPhase - 1)), t \in Tracks : plan[r][t] /= f[t]' \
  '    /\ TRUE'

for config in SwapRotationPR SwapRotationTrackPoolsPR SwapRotationMergeResplitPR; do
  echo "TLA+ rotation PR model ($config)"
  run_tlc "specs/tla/$config.cfg" specs/tla/SwapRotationPR.tla
  run_rotation_mutation "specs/tla/$config.cfg" "$config allows an own track" "NoOwnTrack" \
    '/\ p /= Owner[t]' '/\ TRUE'
  run_rotation_mutation "specs/tla/$config.cfg" "$config allows a repeated pair" "NoRepeat" \
    '/\ <<t, p>> \notin seen' '/\ TRUE'
done
# In a 2 x 2 re-split group a person can take only one track, so the
# two-track mutation runs on the two modes that move one side.
for config in SwapRotationPR SwapRotationTrackPoolsPR; do
  run_rotation_mutation "specs/tla/$config.cfg" "$config gives a person two tracks" "AtMostOneTrackPerPerson" \
    '/\ \A other \in Tracks : assigned[other] /= p' '/\ TRUE'
done
run_rotation_mutation specs/tla/SwapRotationTrackPoolsPR.cfg "track pools ignore the group rule" "GroupRule" \
  '/\ GroupMatches(t, p)' '/\ TRUE'
run_rotation_mutation specs/tla/SwapRotationMergeResplitPR.cfg "a re-split separates a person from their track" "ResplitKeepsUnits" \
  '/\ trackGroup'"'"' = [t \in Tracks |-> g[Owner[t]]]' \
  '/\ trackGroup'"'"' \in [Tracks -> 0..(Groups - 1)]'
run_rotation_mutation specs/tla/SwapRotationMergeResplitPR.cfg "a re-split changes the group sizes" "ResplitKeepsUnits" \
  '\E g \in Splits :' '\E g \in [Participants -> 0..(Groups - 1)] :'

echo "TLA+ reveal PR model"
run_tlc specs/tla/SwapRevealPR.cfg specs/tla/SwapRevealPR.tla
echo "TLA+ queue reveal PR model"
run_tlc specs/tla/SwapRevealQueuePR.cfg specs/tla/SwapRevealQueuePR.tla
run_reveal_mutation "event state leaves the domain" "TypeOK" \
  '    /\ eventState'"'"' = "revealed"' \
  '    /\ eventState'"'"' = "reveal"'
run_reveal_mutation "publish ignores the host command" "NoRevealBeforeHostAction" \
  '    /\ hostCommand
    /\ hostEligible
    /\ ReadyToPublish' \
  '    /\ TRUE
    /\ TRUE
    /\ ReadyToPublish'
run_reveal_mutation "publish ignores active assignments" "NoRevealWithActiveAssignments" \
  '    /\ hostEligible
    /\ ReadyToPublish' \
  '    /\ hostEligible
    /\ (IF QueueMode THEN queueDone ELSE planComplete)'
run_reveal_mutation "assignment fact leaks in hidden mode" "NoIdentityBeforeReveal" \
  '    /\ projection = SafeProjection' \
  '    /\ projection = AssignmentFacts'
run_reveal_open_mutation "owner fact leaks in open mode" "NoIdentityBeforeReveal" \
  '    /\ projection = SafeProjection' \
  '    /\ projection = SafeProjection \cup OwnerFacts'
run_reveal_open_mutation "title fact leaks in open mode" "NoIdentityBeforeReveal" \
  '    /\ projection = SafeProjection' \
  '    /\ projection = SafeProjection \cup TitleFacts'
run_reveal_open_mutation "comments fact leaks in open mode" "NoIdentityBeforeReveal" \
  '    /\ projection = SafeProjection' \
  '    /\ projection = SafeProjection \cup CommentFacts'
run_reveal_open_mutation "seed owner appears as an open assignment" "NoIdentityBeforeReveal" \
  '    /\ projection = SafeProjection' \
  '    /\ projection = SafeProjection \cup {[kind |-> "assignment", track |-> t, who |-> Owner[t]] : t \in Tracks}'
run_reveal_mutation "stream-safe starts off" "StreamSafeDefault" \
  '    /\ streamSafe = TRUE' \
  '    /\ streamSafe = FALSE'
run_reveal_mutation "presenter starts with full identities" "StreamSafeDefault" \
  '    /\ presenter = {}' \
  '    /\ presenter = FullProjection'
run_reveal_mutation "stream-safe turns off without confirmation" "StreamSafeDefault" \
  '    /\ streamSafe
    /\ confirmed
    /\ streamSafe'"'"' = FALSE' \
  '    /\ streamSafe
    /\ TRUE
    /\ streamSafe'"'"' = FALSE'
run_reveal_mutation "publish ignores an incomplete plan" "PublishedImpliesPlanComplete" \
  '    /\ hostEligible
    /\ ReadyToPublish' \
  '    /\ TRUE
    /\ active = {}'
run_reveal_queue_mutation "a queue publishes before it is done" "PublishedImpliesQueueDone" \
  '    /\ hostEligible
    /\ ReadyToPublish' \
  '    /\ TRUE
    /\ active = {}'
run_reveal_queue_mutation "a queue finishes with a track still out" "QueueDoneImpliesStoppedOrSettled" \
  '    /\ eventState = "active"
    /\ settled = Tracks' \
  '    /\ eventState = "active"
    /\ TRUE'
run_reveal_queue_mutation "a paused event finishes its queue" "NoPausedFinish" \
  '    /\ eventState = "active"
    /\ settled = Tracks' \
  '    /\ eventState \in {"active", "paused"}
    /\ settled = Tracks'
# D-124: a finished queue settles only tracks that a turn resolved.
run_reveal_mutation "a track settles without work" "SettledWasWorked" \
  'Settle(t) ==
    /\ eventState = "active"
    /\ t \in worked' \
  'Settle(t) ==
    /\ eventState = "active"
    /\ TRUE'
run_reveal_mutation "a settled track is claimed again" "SettledIsFinal" \
  'Claim(t, p) ==
    /\ eventState = "active"
    /\ t \notin settled' \
  'Claim(t, p) ==
    /\ eventState = "active"
    /\ TRUE'
run_reveal_mutation "a blocked press publishes without a new press" "NoBlockedPressPublishes" \
  '    /\ hostEligible
    /\ ReadyToPublish' \
  '    /\ TRUE
    /\ ReadyToPublish'
# D-137: the album art is posted at the reveal, before the album, and only
# when it was uploaded. It cannot change after the reveal.
run_reveal_mutation "art is posted after the album" "ArtBeforeAlbum" \
  '    /\ posts'"'"' = posts \o ArtPosts \o <<"album">>' \
  '    /\ posts'"'"' = posts \o <<"album">> \o ArtPosts'
run_reveal_mutation "the publish posts no album" "PublishedImpliesAlbumPosted" \
  '    /\ posts'"'"' = posts \o ArtPosts \o <<"album">>' \
  '    /\ posts'"'"' = posts \o ArtPosts'
run_reveal_mutation "art is posted before the reveal" "ArtPostedOnlyAfterReveal" \
  '    /\ artUploaded'"'"' = TRUE
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
                    confirmed, planComplete, queueDone, settled, worked, stopped, bad_finish,
                    bad_stop, roundOpen, projection, presenter, artAtReveal, posts>>' \
  '    /\ artUploaded'"'"' = TRUE
    /\ posts'"'"' = posts \o <<"art">>
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
                    confirmed, planComplete, queueDone, settled, worked, stopped, bad_finish,
                    bad_stop, roundOpen, projection, presenter, artAtReveal>>'
run_reveal_mutation "an upload after the reveal runs" "NoArtChangeAfterReveal" \
  'UploadArt ==
    /\ eventState /= "revealed"' \
  'UploadArt ==
    /\ TRUE'

echo "TLA+ fill-in PR model"
run_tlc specs/tla/SwapFillInPR.cfg specs/tla/SwapFillInPR.tla
echo "TLA+ fill-in leave and restore PR model"
run_tlc specs/tla/SwapFillInLeavePR.cfg specs/tla/SwapFillInLeave.tla
echo "TLA+ fill-in mutations"
run_fill_in_leave_mutation "clock leaves the natural numbers" "TypeOK" \
  "now' = now + 1" "now' = -1"
run_fill_in_mutation "fill-in offer ignores the seen ledger" "NoRepeat" \
  '/\ <<cell[2], p>> \notin seen' '/\ TRUE'
run_fill_in_leave_mutation "planned offer repeats a seen pair" "NoRepeat" \
  '            /\ <<t, p>> \notin seen' '            /\ TRUE'
run_fill_in_leave_mutation "an expired pair is offered again" "NoExpiredReoffer" \
  '    /\ <<cell[2], p>> \notin expired' '    /\ TRUE'
run_fill_in_mutation "fill-in allows the track owner" "NoOwnTrack" \
  '/\ p /= Owner[cell[2]]' '/\ TRUE'
run_fill_in_owner_mutation "planned offer uses the track owner" "NoOwnTrack" \
  '            /\ p /= Owner[t]' '            /\ TRUE'
run_fill_in_mutation "auto chain records the wrong first tier" "Tier1BeforeTier2" \
  '                              IF chain.offers = 0 THEN 1 ELSE chain.first_tier,' \
  '                              IF chain.offers = 0 THEN 2 ELSE chain.first_tier,'
run_fill_in_mutation "auto chain offers tier 2 while tier 1 is eligible" "Tier2OnlyNoTier1" \
  '       /\ t1 = {}' '       /\ TRUE'
run_fill_in_mutation "host list offers tier 2 while tier 1 is eligible" "Tier2OnlyNoTier1" \
  '                     /\ HostList[i] \in best' \
  '                     /\ HostList[i] \in t1 \cup t2'
run_fill_in_mutation "host appoint offers tier 2 while tier 1 is eligible" "Tier2OnlyNoTier1" \
  '       IN /\ \/ p \in t1
             \/ (t1 = {} /\ p \in t2)' \
  '       IN /\ \/ p \in t1
             \/ p \in t2'
run_fill_in_mutation "a second extra turn is offered in one round" "OneExtraPerRound" \
  '        /\ <<cell[1], p>> \notin extra_used' '        /\ TRUE'
run_fill_in_mutation "extra turn uses the handoff budget" "ExtraTurnOutsideBudget" \
  '              (IF o.tier = 2
               THEN budget_used' \
  '              (IF o.tier = 2
               THEN [ budget_used EXCEPT ![o.person] = budget_used[o.person] + 1 ]'
run_fill_in_mutation "edit due is before the claim" "ClaimBeforeEdit" \
  '                           ELSE now + FillInEditWindow' \
  '                           ELSE now - 1'
run_fill_in_mutation "a claim does not keep the host due" "ClaimBeforeEdit" \
  '                       !.due =
                           IF o.source = "appoint"
                           THEN o.due
                           ELSE now + FillInEditWindow' \
  '                       !.due = now + FillInEditWindow'
run_fill_in_leave_mutation "claim after the claim window" "ClaimBeforeEdit" \
  'LET o == planned
    IN /\ o /= NoOffer
       /\ o.source = "planned"
       /\ o.status = "offered"
       /\ now <= o.claim_by' \
  'LET o == planned
    IN /\ o /= NoOffer
       /\ o.source = "planned"
       /\ o.status = "offered"
       /\ TRUE'
run_fill_in_leave_mutation "planned submit after the due time" "SubmitBeforeDue" \
  'LET o == planned
    IN /\ o /= NoOffer
       /\ o.status = "claimed"
       /\ now <= o.due' \
  'LET o == planned
    IN /\ o /= NoOffer
       /\ o.status = "claimed"
       /\ TRUE'
run_fill_in_leave_mutation "fill submit after the due time" "SubmitBeforeDue" \
  'LET o == fill
    IN /\ o /= NoOffer
       /\ o.status = "claimed"
       /\ now <= o.due' \
  'LET o == fill
    IN /\ o /= NoOffer
       /\ o.status = "claimed"
       /\ TRUE'
run_fill_in_leave_mutation "restore accepts after the window" "RestoreExpiry" \
  '    /\ membership[p] = "left"
    /\ now <= restore_at + RestoreWindow
    /\ membership'"'"' = [ membership EXCEPT ![p] = "active" ]' \
  '    /\ membership[p] = "left"
    /\ TRUE
    /\ membership'"'"' = [ membership EXCEPT ![p] = "active" ]'
run_fill_in_leave_mutation "restore declines after the window" "RestoreExpiry" \
  '    /\ membership[p] = "left"
    /\ now <= restore_at + RestoreWindow
    /\ restore_status'"'"' = "declined"' \
  '    /\ membership[p] = "left"
    /\ TRUE
    /\ restore_status'"'"' = "declined"'
run_fill_in_leave_mutation "restore expires at the window boundary" "RestoreExpiry" \
  '    /\ now > restore_at + RestoreWindow' \
  '    /\ now >= restore_at + RestoreWindow'
run_fill_in_leave_mutation "planned turn ignores a leave" "NoFutureAfterLeave" \
  '       ELSE /\ membership[p] = "active"' \
  '       ELSE /\ TRUE'
run_fill_in_leave_mutation "a restored person gets the restore round" "NoFutureAfterLeave" \
  '    /\ restored_round'"'"' = [ restored_round EXCEPT ![p] = round ]' \
  '    /\ restored_round'"'"' = [ restored_round EXCEPT ![p] = round + 1 ]'
run_fill_in_leave_mutation "a leaver keeps an active fill offer" "NoFutureAfterLeave" \
  '          /\ fill'"'"' =
               (IF fill_active
                THEN [ fill EXCEPT
                           !.status = SkippedStatus(fill.status = "claimed"),
                           !.ended_at =
                               IF fill.status = "claimed" THEN now ELSE NoTime ]
                ELSE fill)' \
  '          /\ fill'"'"' = fill'
run_fill_in_mutation "a round advances without the host" "NoAutoAdvance" \
  '/\ FALSE \* MUTATION HOOK: auto round advance stays disabled' \
  '/\ TRUE \* MUTATION HOOK: auto round advance stays disabled'
run_fill_in_mutation "an auto chain starts from a gap" "AutoChainFromStranded" \
  '/\ decision = NoDecision
    /\ StrandedAssignment(cell)' \
  '/\ decision = NoDecision
    /\ TRUE'
run_fill_in_mutation "a host list leaves an ineligible person untried" "HostListScanned" \
  '                                          HostListUnusable(chain.cell, chain.tried) ]' \
  '                                          {} ]'
run_fill_in_mutation "auto chain exceeds the offer budget" "ChainBudget" \
  '                            !.offers = chain.offers + 1,
                            !.tried = chain.tried \cup {p},
                            !.has_offer = TRUE,
                            !.first_tier =
                                IF chain.offers = 0 THEN 1 ELSE chain.first_tier,' \
  '                            !.offers = AutoChainOffers + 1,
                            !.tried = chain.tried \cup {p},
                            !.has_offer = TRUE,
                            !.first_tier =
                                IF chain.offers = 0 THEN 1 ELSE chain.first_tier,'
run_fill_in_mutation "host list exceeds the entry budget" "ChainBudget" \
  '                          !.offers = chain.offers + 1,
                          !.tried = chain.tried \cup passed \cup {p},' \
  '                          !.offers = Len(HostList) + 1,
                          !.tried = chain.tried \cup passed \cup {p},'
run_fill_in_mutation "an exhausted gap opens a host decision" "ChainBudget" \
  "    /\ decision' = IF StrandedAssignment(chain.cell)
                   THEN chain.cell ELSE NoDecision" \
  "    /\ decision' = chain.cell"

echo "TLA+ classic hole PR model"
run_tlc specs/tla/SwapHolePR.cfg specs/tla/SwapHolePR.tla
# A hole is a cell that nobody claims. The mutation offers it to the track
# seeder, which the own-track rule must catch.
run_named_mutation "a hole is offered to its own seeder" "NoOwnTrack" \
  specs/tla/SwapFillIn.tla \
  specs/tla/SwapHolePR.cfg \
  specs/tla/SwapHoleMutation.tla \
  '          /\ planned'"'"' = (IF can THEN PlannedRecord(r, t, p)
                         ELSE IF hole THEN HoleRecord(r, t, p)
                         ELSE NoOffer)' \
  '          /\ planned'"'"' = (IF can THEN PlannedRecord(r, t, p)
                         ELSE IF hole THEN PlannedRecord(r, t, Owner[t])
                         ELSE NoOffer)' \
  "specs/tla/SwapHolePR.tla"
# A hole does not consume the round for the absent person: the pair stays out
# of the seen ledger.
run_named_mutation "a hole marks its pair seen" "NoHoleSeen" \
  specs/tla/SwapFillIn.tla \
  specs/tla/SwapHolePR.cfg \
  specs/tla/SwapHoleMutation.tla \
  '          /\ UNCHANGED <<expired, now, membership, seen, regular_seen,
                          extra_used, budget_used, restore_person, restore_status,
                          restore_at, restore_answer_at, restored_round>>' \
  '          /\ seen'"'"' = seen \cup {<<t, p>>}
          /\ UNCHANGED <<expired, now, membership, regular_seen,
                          extra_used, budget_used, restore_person, restore_status,
                          restore_at, restore_answer_at, restored_round>>' \
  "specs/tla/SwapHolePR.tla"

echo "TLA+ queue PR model"
run_tlc specs/tla/SwapQueuePR.cfg specs/tla/SwapQueuePR.tla
run_queue_mutation "an expiry pauses the person" "NoExpiryPause" \
  "    /\ UNCHANGED <<claimed, seen, due, claim_at, self_paused, readiness," \
  "    /\ readiness' = [readiness EXCEPT ![p] = \"paused\"]
    /\ UNCHANGED <<claimed, seen, due, claim_at, self_paused,"
run_queue_mutation "a newer file replaces a moved track" "NoReplaceAfterMove" \
  '    /\ t \notin moved' \
  '    /\ TRUE'
run_queue_mutation "ready gate removed" "ReadyGate" \
  '            /\ readiness[p] = "ready"' \
  '            /\ TRUE'
run_queue_mutation "claim window ignored" "ClaimWithinWindow" \
  '    /\ Clock <= due[t][p]' \
  '    /\ TRUE'
run_queue_mutation "an expiry fires while paused" "NoExpiryWhilePaused" \
  'Expire(t, p) ==
    /\ <<t, p>> \in offered
    /\ eventState = "active"' \
  'Expire(t, p) ==
    /\ <<t, p>> \in offered
    /\ TRUE'
run_queue_mutation "a deadline opens a decision while paused" "NoDecisionWhilePaused" \
  '    /\ <<t, p>> \notin decision
    /\ eventState = "active"' \
  '    /\ <<t, p>> \notin decision
    /\ TRUE'
run_queue_mutation "auto-skip ignores the grace" "AutoSkipAfterGrace" \
  '    /\ now >= claim_at[t][p] + AutoSkipGrace' \
  '    /\ now >= claim_at[t][p]'
# D-126: a pause also freezes the auto-skip.
run_queue_mutation "the auto-skip fires while paused" "NoAutoSkipWhilePaused" \
  'MissClaimed(t, p) ==
    /\ autoSkip
    /\ eventState = "active"' \
  'MissClaimed(t, p) ==
    /\ autoSkip
    /\ TRUE'
run_queue_mutation "a claim records the real clock while paused" "ClaimWithinWindow" \
  '    /\ claim_at'"'"' = [claim_at EXCEPT ![t][p] = Clock]' \
  '    /\ claim_at'"'"' = [claim_at EXCEPT ![t][p] = now]'
run_queue_mutation "a resume leaves a deadline behind" "ClaimWithinWindow" \
  '        /\ due'"'"' = [t \in Tracks |->
                      [p \in Participants |-> due[t][p] + shift]]' \
  '        /\ due'"'"' = due'
run_queue_mutation "last-resort guard ignored" "LastResortOnlyNeeded" \
  'ReofferAllowed(t, p) == ~OtherCanTake(t, p)' \
  'ReofferAllowed(t, p) == TRUE'
run_queue_mutation "event pause ignored" "NoPausedWave" \
  'Wave(f) ==
    /\ eventState = "active"' \
  'Wave(f) ==
    /\ TRUE'
run_queue_mutation "claim target ignored" "ClaimsWithinCap" \
  '            /\ Claims(p) < ClaimsPerParticipant' \
  '            /\ TRUE'
run_queue_mutation "two active offers" "AtMostOneOfferPerPerson" \
  '            /\ \A t \in Tracks : <<t, p>> \notin offered /\ <<t, p>> \notin claimed' \
  '            /\ TRUE'
run_queue_mutation "a person holds two active tracks" "AtMostOneActivePerPerson" \
  '            /\ \A t \in Tracks : <<t, p>> \notin offered /\ <<t, p>> \notin claimed' \
  '            /\ TRUE'
run_queue_mutation "wave gives one track to two people" "AtMostOneOfferPerTrack" \
  '    /\ \A p, q \in Participants :
         (p /= q /\ f[p] /= NoTrack /\ f[q] /= NoTrack) => f[p] /= f[q]' \
  '    /\ TRUE'
run_queue_mutation "a track is claimed by two people" "AtMostOneClaimPerTrack" \
  '    /\ \A p, q \in Participants :
         (p /= q /\ f[p] /= NoTrack /\ f[q] /= NoTrack) => f[p] /= f[q]' \
  '    /\ TRUE'
run_queue_mutation "wave repeats a seen pair" "NoRepeat" \
  '    /\ <<t, p>> \notin seen' \
  '    /\ TRUE'
run_queue_mutation "left participant gets an offer" "EligibilityGate" \
  '/\ p \notin Left' \
  '/\ TRUE'
run_queue_mutation "own track offered" "NoOwnOffer" \
  '    /\ Owner[t] /= p' \
  '    /\ TRUE'
run_queue_mutation "a missed deadline moves the track without auto-skip" "NoSilentMove" \
  'MissClaimed(t, p) ==
    /\ autoSkip' \
  'MissClaimed(t, p) ==
    /\ TRUE'
run_queue_mutation "a missed deadline drops the track before a decision" "DecisionHoldsTrack" \
  "    /\\ decision' = decision \\cup {<<t, p>>}
    /\\ bad_decision_paused' = (bad_decision_paused \\/ eventState /= \"active\")
    /\\ UNCHANGED <<offered, claimed," \
  "    /\\ decision' = decision \\cup {<<t, p>>}
    /\\ bad_decision_paused' = (bad_decision_paused \\/ eventState /= \"active\")
    /\\ claimed' = claimed \\ {<<t, p>>}
    /\\ UNCHANGED <<offered,"

echo "TLA+ alt-account link and host remove PR model"
run_tlc specs/tla/SwapLinkPR.cfg specs/tla/SwapLinkPR.tla
# An offer that reads only the account and not the linked group. The link has
# to exist first, so the guard must read Group.
run_link_mutation "an offer ignores the linked seen set" "NoGroupRepeat" \
  '    /\ \A q \in Group(a) : <<q, t>> \notin seen' \
  '    /\ TRUE'
run_link_mutation "an offer ignores the linked own track" "NoGroupOwn" \
  '    /\ \A q \in Group(a) : Owner[t] /= q' \
  '    /\ TRUE'
# A link that copies the seen ledger instead of reading the union. The unlink
# could not restore the previous state, and the copy writes a row that no
# receipt wrote.
run_link_mutation "a link copies the seen ledger" "SeenOnlyByTouch" \
  '    /\ UNCHANGED <<seen, touched, active, held, removed, blocked>>' \
  '    /\ seen'"'"' = seen \cup {<<a, r>> : r \in {s \in Tracks : <<b, s>> \in seen}}
    /\ UNCHANGED <<touched, active, held, removed, blocked>>'
# A link that moves the other account's turn into the first account. The open
# round then has two holders for one track.
run_link_mutation "a link duplicates a turn in the open round" "AtMostOneActivePerTrack" \
  '    /\ \A t \in Tracks : <<a, t>> \notin Turn /\ <<b, t>> \notin Turn
    /\ linked'"'"' = linked \cup {<<a, b>>, <<b, a>>}
    /\ UNCHANGED <<seen, touched, active, held, removed, blocked>>' \
  '    /\ linked'"'"' = linked \cup {<<a, b>>, <<b, a>>}
    /\ active'"'"' = active \cup {<<a, r>> : r \in {s \in Tracks : <<b, s>> \in active}}
    /\ UNCHANGED <<seen, touched, held, removed, blocked>>'
# A removal that keeps the held turn would leave a removed person holding a
# track.
run_link_mutation "a removal keeps the held turn" "NoTurnAfterRemove" \
  '    /\ held'"'"' = held \ {<<a, t>> : t \in Tracks}' \
  '    /\ held'"'"' = held'
# A removal that writes a receipt would burn the track for the next holder.
run_link_mutation "a removal writes a seen row" "SeenOnlyByTouch" \
  '    /\ active'"'"' = active \ {<<a, t>> : t \in Tracks}
    /\ held'"'"' = held \ {<<a, t>> : t \in Tracks}
    /\ UNCHANGED <<linked, seen, touched, blocked>>' \
  '    /\ seen'"'"' = seen \cup {<<a, r>> : r \in {s \in Tracks : <<a, s>> \in active}}
    /\ active'"'"' = active \ {<<a, t>> : t \in Tracks}
    /\ held'"'"' = held \ {<<a, t>> : t \in Tracks}
    /\ UNCHANGED <<linked, touched, blocked>>'
# D-110: a ban that blocks only the account in hand. Its linked account is
# blocked through the group but stays in the event.
run_link_mutation "a ban blocks one account of the group" "BlockedIsOut" \
  '    /\ removed'"'"' = removed \cup Group(a)' \
  '    /\ removed'"'"' = removed \cup {a}'
# A ban that keeps the held turns of the group leaves a blocked person
# holding a track.
run_link_mutation "a ban keeps the held turns" "NoBlockedTurn" \
  '    /\ held'"'"' = held \ {<<q, t>> : q \in Group(a), t \in Tracks}' \
  '    /\ held'"'"' = held'
# A restore that ignores the block lets a blocked person back in.
run_link_mutation "a restore ignores the block" "BlockedIsOut" \
  '    /\ a \in removed
    /\ ~IsBlocked(a)' \
  '    /\ a \in removed'

echo "TLA+ single-writer PR model"
run_tlc specs/tla/SwapWriterPR.cfg specs/tla/SwapWriter.tla
run_writer_mutation "send skips the fencing check" "SingleWriterSends" \
  '    /\ view[m] = lease.epoch
    /\ sendLog'"'"'' \
  '    /\ TRUE
    /\ sendLog'"'"''
run_writer_mutation "start accepts a fresh foreign lease" "NoPreemptWhileFresh" \
  '    /\ ~ForeignFresh(m)' \
  '    /\ TRUE'
run_writer_mutation "takeover keeps the epoch" "SingleWriterSends" \
  'Takeover(m) ==
    /\ lease.epoch < MaxEpoch
    /\ lease'"'"' = [holder |-> m, epoch |-> lease.epoch + 1, hb |-> now]
    /\ view'"'"' = [view EXCEPT ![m] = IF view[m] > 0 THEN lease.epoch + 1 ELSE 0]' \
  'Takeover(m) ==
    /\ lease.epoch < MaxEpoch
    /\ lease'"'"' = [holder |-> m, epoch |-> lease.epoch, hb |-> now]
    /\ view'"'"' = [view EXCEPT ![m] = IF view[m] > 0 THEN lease.epoch ELSE 0]'
echo "TLA+ inbound PR model"
run_tlc specs/tla/SwapInboundPR.cfg specs/tla/SwapInbound.tla
run_inbound_mutation "the backfill advances the cursor before processing" "CursorSafe" \
  "    /\\ cursor' = cursor
" \
  "    /\\ cursor' = cursor + 1
"
run_inbound_mutation "lateness uses the processing time" "OnTimeAccepted" \
  'IF sentAt[m] > due /\ ~Held /\ ~expired THEN "late"' \
  'IF now > due /\ ~Held /\ ~expired THEN "late"'
run_inbound_mutation "the deadline tick expires before the backfill" "NoPenaltyForOutage" \
  '/\ ~gapPending \* expiry waits for the backfill' \
  '/\ TRUE \* expiry waits for the backfill'
run_inbound_mutation "the deadline tick ignores the outage hold" "NoPenaltyForOutage" \
  '/\ ~Held \* a held deadline waits for the host' \
  '/\ TRUE \* a held deadline waits for the host'
run_inbound_mutation "a reconnect holds no deadline for the gateway window" "NoPenaltyForOutage" \
  "       /\\ holds' = IF ~expired /\\ ~submitted /\\ w[1] < due /\\ due <= w[2]
                   THEN holds \\cup {w} ELSE holds" \
  "       /\\ holds' = holds"
run_inbound_mutation "an outage moves the deadline without the host" "DeadlineOnlyByHost" \
  "due' = due \\* only a host action moves a deadline" \
  "due' = IF from < due /\\ due <= to THEN due + (to - from) ELSE due"
run_inbound_mutation "a second read processes the message again" "ExactlyOnce" \
  'IF processed[m] = 0' \
  'IF TRUE'
run_inbound_property_mutation "a reconnect skips the backfill" "NoLostMessage" \
  "    /\\ up /\\ ~online
    /\\ online' = TRUE
    /\\ gapPending' = TRUE" \
  "    /\\ up /\\ ~online
    /\\ online' = TRUE
    /\\ gapPending' = FALSE"

echo "TLA+ guidance PR model"
run_tlc specs/tla/SwapGuidancePR.cfg specs/tla/SwapGuidance.tla
for witness in NeverOverdue NeverInvited NeverFillDecision NeverRevealTask NeverRefusal NeverRevealed NeverStrandedOpen; do
  run_guidance_witness "$witness"
done
run_guidance_mutation "state leaves the domain" "TypeOK" \
  '    /\ st'"'"' = [st EXCEPT ![p] = "seeded"]' \
  '    /\ st'"'"' = [st EXCEPT ![p] = "seed"]'
run_guidance_mutation "claim sends no track file" "TaskAnnounced" \
  '    /\ told'"'"' = [told EXCEPT ![p] = "track_file"]' \
  '    /\ told'"'"' = told'
run_guidance_mutation "the deadline prompt offers only Leave" "NoDeadEnd" \
  'actions |-> {"send_file", "extend", "leave"}' \
  'actions |-> {"leave"}'
run_guidance_mutation "the extension DM does not say to send the file" "NoDeadEnd" \
  'extended   |-> [task |-> "edit", actions |-> {"send_file"}' \
  'extended   |-> [task |-> "edit", actions |-> {}'
run_guidance_mutation "the offer DM has no Claim or Skip button" "NoDeadEnd" \
  'actions |-> {"claim", "skip", "offer_help", "leave"}' \
  'actions |-> {"leave"}'
run_guidance_mutation "the restore DM has no buttons" "NoDeadEnd" \
  'actions |-> {"restore_ok", "restore_no"}' \
  'actions |-> {}'
run_guidance_mutation "the track file caption asks for nothing" "NoDeadEnd" \
  'track_file |-> [task |-> "edit", actions |-> {"send_file", "leave"}' \
  'track_file |-> [task |-> "edit", actions |-> {"leave"}'
run_guidance_mutation "a deadline opens a decision without a host alert" "HostTaskAnnounced" \
  '    /\ Open(Overdue(p))' \
  "    /\\ decisions' = decisions \\cup {Overdue(p)}
    /\\ UNCHANGED alerted"
run_guidance_mutation "mission control hides the reveal step" "HostTaskAnnounced" \
  'reveal     |-> [task |-> "reveal", actions |-> {"reveal"}' \
  'reveal     |-> [task |-> "none", actions |-> {"reveal"}'
run_guidance_mutation "the open-round line says nothing needs the host" "HostTaskAnnounced" \
  'open_round |-> [task |-> "open_round", actions |-> {"open_round", "pass"}, src |-> "ui/src/views/mission/phase.ts", says |-> "is ready. Open it when you are."]' \
  'open_round |-> [task |-> "none", actions |-> {"open_round", "pass"}, src |-> "ui/src/views/mission/phase.ts", says |-> "Nothing needs you. R03 is ready when you are."]'
run_guidance_mutation "the fill-in card has no Pass action" "HostNoDeadEnd" \
  'fill    |-> {"assign_fill", "pass"}' \
  'fill    |-> {"assign_fill"}'
run_guidance_mutation "the open-round card offers only the pass" "HostNoDeadEnd" \
  'open_round |-> [task |-> "open_round", actions |-> {"open_round", "pass"}' \
  'open_round |-> [task |-> "open_round", actions |-> {"pass"}'
run_guidance_mutation "the reveal card skips the channel step" "HostNoDeadEnd" \
  'reveal_map |-> [task |-> "reveal", actions |-> {"map_channel"}' \
  'reveal_map |-> [task |-> "reveal", actions |-> {"reveal"}'
run_guidance_mutation "a refused seed raises no host alert" "RefusalAlerted" \
  '    /\ refusalAlerts'"'"' = refusalAlerts \cup {p}' \
  '    /\ UNCHANGED refusalAlerts'
run_guidance_mutation "a refused seed offers no way back" "NoDeadEnd" \
  'seed_refused |-> [task |-> "seed", actions |-> {"send_file"}' \
  'seed_refused |-> [task |-> "seed", actions |-> {}'
run_guidance_mutation "the refusal alert outlives the seed" "RefusalCleared" \
  '    /\ refusals'"'"' = refusals \ {p}
    /\ UNCHANGED <<ev, round, fillins, decisions, alerted, mapped, refusalAlerts>>' \
  '    /\ UNCHANGED <<ev, round, fillins, decisions, alerted, mapped, refusals, refusalAlerts>>'

run_restore_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapRestore.tla \
    specs/tla/SwapRestorePR.cfg \
    specs/tla/SwapRestorePR.tla \
    "$3" "$4"
}

echo "TLA+ restore check PR model (D-090)"
run_tlc specs/tla/SwapRestorePR.cfg specs/tla/SwapRestorePR.tla
echo "TLA+ restore check mutations"
run_restore_mutation "a restore skips the restore check" "NoRepeat" \
  "    /\\ paused' = TRUE
    /\\ unread' = People \\ removed" \
  "    /\\ paused' = FALSE
    /\\ unread' = {}"
run_restore_mutation "the check does not add the DM tracks" "NoRepeat" \
  "    /\\ seen' = seen \\cup Mine(p, got)" \
  "    /\\ seen' = seen"
run_restore_mutation "a press from a held person runs" "NoRepeat" \
  "    /\\ ~Held(p)
    /\\ p /= Owner[t]" \
  "    /\\ TRUE
    /\\ p /= Owner[t]"
run_restore_mutation "send to the others reaches an unread person" "NoRepeat" \
  "Held(p) == paused \\/ p \\in unread \\/ p \\in removed" \
  "Held(p) == paused \\/ p \\in removed"
run_restore_mutation "a removed person gets a turn" "NoRepeat" \
  "Held(p) == paused \\/ p \\in unread \\/ p \\in removed" \
  "Held(p) == paused \\/ p \\in unread"
run_restore_mutation "a send runs for a held person" "NoDuplicateFile" \
  "    /\\ ~Held(p)
    /\\ <<p, t>> \\in outbox" \
  "    /\\ TRUE
    /\\ <<p, t>> \\in outbox"
run_restore_mutation "the check keeps a queued file that is in the DM" "NoDuplicateFile" \
  "    /\\ outbox' = outbox \\ Mine(p, got)" \
  "    /\\ outbox' = outbox"

run_cohost_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapCoHost.tla \
    specs/tla/SwapCoHostPR.cfg \
    specs/tla/SwapCoHostMutation.tla \
    "$3" "$4"
}

echo "TLA+ co-host check PR model (MSW-117)"
run_tlc specs/tla/SwapCoHostPR.cfg specs/tla/SwapCoHost.tla
echo "TLA+ co-host mutations"
run_cohost_mutation "a second card is sent for one decision" "AtMostOneCardPerDecision" \
  '    /\ cards[p, d] = 0' '    /\ TRUE'
run_cohost_mutation "a host decision leaves the card live" "NoCardForDecided" \
  "                    IF other = d THEN 0 ELSE cards[p, other]]" \
  "                    IF FALSE THEN 0 ELSE cards[p, other]]"
run_cohost_mutation "a revoked co-host uses a card" "NoCardActionByRevoked" \
  '    /\ IF status[p] = "cohost"' '    /\ IF TRUE'
run_cohost_mutation "a co-host reveals the album" "NoCoHostReveal" \
  "    /\ status[p] = \"host\"
    /\ audit' = audit \\cup
        {[actor |-> p, role |-> status[p], action |-> \"reveal\", round |-> 0]}" \
  "    /\ status[p] \\in {\"host\", \"cohost\"}
    /\ audit' = audit \\cup
        {[actor |-> p, role |-> status[p], action |-> \"reveal\", round |-> 0]}"
run_cohost_mutation "a revoked co-host acts" "NoRevokedAction" \
  'Active(p) == status[p] \in {"host", "cohost"}' \
  'Active(p) == status[p] \in {"host", "cohost", "revoked"}'
run_cohost_mutation "the audit drops the actor role" "AuditNamesActor" \
  '        {[actor |-> p, role |-> status[p], action |-> "open", round |-> r]}' \
  '        {[actor |-> p, role |-> "host", action |-> "open", round |-> r]}'

if [ "$MODE" = "nightly" ]; then
  echo "TLA+ claim nightly model"
  run_tlc specs/tla/SwapClaimNightly.cfg specs/tla/SwapClaimNightly.tla
  echo "TLA+ delivery nightly model"
  run_tlc specs/tla/SwapDeliveryNightly.cfg specs/tla/SwapDeliveryNightly.tla
  echo "TLA+ schedule nightly model"
  run_tlc specs/tla/SwapScheduleNightly.cfg specs/tla/SwapScheduleNightly.tla
  echo "TLA+ reveal nightly model"
  run_tlc specs/tla/SwapRevealNightly.cfg specs/tla/SwapRevealNightly.tla
  echo "TLA+ fill-in nightly model"
  run_tlc specs/tla/SwapFillInNightly.cfg specs/tla/SwapFillInNightly.tla
  echo "TLA+ queue nightly model"
  run_tlc specs/tla/SwapQueueNightly.cfg specs/tla/SwapQueueNightly.tla
  echo "TLA+ single-writer nightly model"
  run_tlc specs/tla/SwapWriterNightly.cfg specs/tla/SwapWriter.tla
  echo "TLA+ inbound nightly model"
  run_tlc specs/tla/SwapInboundNightly.cfg specs/tla/SwapInbound.tla
  echo "TLA+ guidance nightly model"
  run_tlc specs/tla/SwapGuidanceNightly.cfg specs/tla/SwapGuidance.tla
fi
