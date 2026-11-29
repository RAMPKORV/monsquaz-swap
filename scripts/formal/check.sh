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
  java -XX:+UseParallelGC -cp "$TLA_JAR" tlc2.TLC \
    -workers "$TLA_WORKERS" -config "$config" "$module"
}

# Replace one source fragment and require TLC to report the named invariant.
# A parse error or an unrelated failure is not a detected mutation. The
# temporary config checks only the named invariant, so a mutation that trips
# several properties is still counted for the intended one. State exploration
# order varies with the worker count; without this isolation, a mutation could
# report a different invariant and fail the gate.
# The optional eighth argument lists extra helper modules to copy.
run_named_mutation() {
  local label="$1"
  local expected="$2"
  local source="$3"
  local config="$4"
  local module="$5"
  local old="$6"
  local new="$7"
  local helpers="${8:-}"
  local old2="${9:-}"
  local new2="${10:-}"
  local work
  work="$(mktemp -d)"
  python3 - "$old" "$new" "$old2" "$new2" "$source" "$work/$(basename "$source")" <<'PY'
import pathlib
import sys

old = sys.argv[1]
new = sys.argv[2]
old2 = sys.argv[3]
new2 = sys.argv[4]
source = pathlib.Path(sys.argv[5]).read_text()
if old not in source:
    raise SystemExit(f"mutation pattern not found: {old}")
source = source.replace(old, new, 1)
if old2:
    if old2 not in source:
        raise SystemExit(f"second mutation pattern not found: {old2}")
    source = source.replace(old2, new2, 1)
pathlib.Path(sys.argv[6]).write_text(source)
PY
  cp "$module" "$work/$(basename "$module")"
  for helper in $helpers; do
    cp "$helper" "$work/$(basename "$helper")"
  done
  grep -v '^INVARIANT ' "$config" >"$work/$(basename "$config")"
  echo "INVARIANT ${expected}" >>"$work/$(basename "$config")"
  if java -XX:+UseParallelGC -cp "$TLA_JAR" tlc2.TLC \
      -workers "$TLA_WORKERS" -config "$work/$(basename "$config")" "$work/$(basename "$module")" \
      >"$work/tlc.log" 2>&1; then
    echo "mutation '$label' did not fail" >&2
    cat "$work/tlc.log" >&2
    rm -rf "$work"
    return 1
  fi
  if ! grep -q "Invariant $expected is violated" "$work/tlc.log"; then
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
  run_rotation_mutation_with_config \
    specs/tla/SwapRotationPR.cfg "$1" "$2" "$3" "$4"
}

run_rotation_mutation_with_config() {
  local config="$1"
  run_named_mutation "$2" "$3" \
    specs/tla/SwapRotation.tla \
    "$config" \
    specs/tla/SwapRotationPR.tla \
    "$4" "$5"
}

run_reveal_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapReveal.tla \
    specs/tla/SwapRevealMutation.cfg \
    specs/tla/SwapRevealMutation.tla \
    "$3" "$4" "" "${5:-}" "${6:-}"
}

run_reveal_open_mutation() {
  run_named_mutation "$1" "$2" \
    specs/tla/SwapReveal.tla \
    specs/tla/SwapRevealOpenMutation.cfg \
    specs/tla/SwapRevealMutation.tla \
    "$3" "$4" "" "${5:-}" "${6:-}"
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

run_async_mutation_in() {
  local config="$1"
  shift
  run_named_mutation "$1" "$2" \
    specs/tla/SwapAsync.tla \
    "$config" \
    specs/tla/SwapAsyncMutation.tla \
    "$3" "$4"
}

run_async_mutation() {
  run_async_mutation_in specs/tla/SwapAsyncMutation.cfg "$@"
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

echo "TLA+ delivery PR model"
run_tlc specs/tla/SwapDeliveryPR.cfg specs/tla/SwapDeliveryPR.tla
run_delivery_mutation "ack an unsent effect" "AckedWereSent" '/\ e \in sent' '/\ TRUE'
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

echo "TLA+ rotation PR model (participants)"
run_tlc specs/tla/SwapRotationPR.cfg specs/tla/SwapRotationPR.tla
run_rotation_mutation "rotation allows an own track" "NoOwnTrack" \
  '/\ p /= Owner[t]' '/\ TRUE'
run_rotation_mutation "rotation allows a repeated pair" "NoRepeat" \
  '/\ <<t, p>> \notin seen' '/\ TRUE'
run_rotation_mutation "rotation ignores the group rule" "GroupRule" \
  '/\ GroupMatches(t, p)' '/\ TRUE'

echo "TLA+ rotation PR model (track pools)"
run_tlc specs/tla/SwapRotationTrackPoolsPR.cfg specs/tla/SwapRotationPR.tla
run_rotation_mutation_with_config specs/tla/SwapRotationTrackPoolsPR.cfg \
  "track pools allow an own track" "NoOwnTrack" \
  '/\ p /= Owner[t]' '/\ TRUE'
run_rotation_mutation_with_config specs/tla/SwapRotationTrackPoolsPR.cfg \
  "track pools allow a repeated pair" "NoRepeat" \
  '/\ <<t, p>> \notin seen' '/\ TRUE'
run_rotation_mutation_with_config specs/tla/SwapRotationTrackPoolsPR.cfg \
  "track pools ignore the group rule" "GroupRule" \
  '/\ GroupMatches(t, p)' '/\ TRUE'

echo "TLA+ rotation PR model (merge and re-split)"
run_tlc specs/tla/SwapRotationMergeResplitPR.cfg specs/tla/SwapRotationPR.tla
run_rotation_mutation_with_config specs/tla/SwapRotationMergeResplitPR.cfg \
  "merge and re-split allow an own track" "NoOwnTrack" \
  '/\ p /= Owner[t]' '/\ TRUE'
run_rotation_mutation_with_config specs/tla/SwapRotationMergeResplitPR.cfg \
  "merge and re-split allow a repeated pair" "NoRepeat" \
  '/\ <<t, p>> \notin seen' '/\ TRUE'

echo "TLA+ reveal PR model"
run_tlc specs/tla/SwapRevealPR.cfg specs/tla/SwapRevealPR.tla
run_reveal_mutation "event state leaves the domain" "TypeOK" \
  '    /\ eventState'"'"' = "revealed"' \
  '    /\ eventState'"'"' = "reveal"'
run_reveal_mutation "publish ignores the host command" "NoRevealBeforeHostAction" \
  '    /\ hostCommand
    /\ hostEligible
    /\ active = {}' \
  '    /\ TRUE
    /\ active = {}'
run_reveal_mutation "publish ignores active assignments" "NoRevealWithActiveAssignments" \
  '    /\ hostEligible
    /\ active = {}' \
  '    /\ hostEligible
    /\ TRUE'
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
  '    /\ hostEligible'"'"' = (active = {} /\ planComplete /\ commitmentVerified)' \
  '    /\ hostEligible'"'"' = (active = {} /\ TRUE /\ commitmentVerified)' \
  '    /\ hostEligible
    /\ active = {}
    /\ planComplete
    /\ commitmentVerified' \
  '    /\ hostEligible
    /\ active = {}
    /\ TRUE
    /\ commitmentVerified'
run_reveal_mutation "publish ignores an unverified commitment" "PublishedImpliesCommitmentVerified" \
  '    /\ hostEligible'"'"' = (active = {} /\ planComplete /\ commitmentVerified)' \
  '    /\ hostEligible'"'"' = (active = {} /\ planComplete /\ TRUE)' \
  '    /\ hostEligible
    /\ active = {}
    /\ planComplete
    /\ commitmentVerified' \
  '    /\ hostEligible
    /\ active = {}
    /\ planComplete
    /\ TRUE'
run_reveal_mutation "a blocked press publishes without a new press" "NoBlockedPressPublishes" \
  '    /\ hostEligible
    /\ active = {}' \
  '    /\ TRUE
    /\ active = {}'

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

echo "TLA+ async PR model"
run_tlc specs/tla/SwapAsyncPR.cfg specs/tla/SwapAsyncPR.tla
run_async_mutation "strike count leaves the bound" "TypeOK" \
  "    /\ strikes' = [strikes EXCEPT ![p] = 0]" \
  "    /\ strikes' = [strikes EXCEPT ![p] = 3]"
run_async_mutation "ready gate removed" "ReadyGate" \
  '            /\ readiness[p] = "ready"' \
  '            /\ TRUE'
run_async_mutation "claim window ignored" "ClaimWithinWindow" \
  '    /\ now <= due[t][p]' \
  '    /\ TRUE'
run_async_mutation "expiry ban removed" "NoExpiredReoffer" \
  '    /\ (<<t, p>> \notin expired \/ ReofferAllowed(t, p))' \
  '    /\ TRUE'
run_async_mutation "participant cooldown ignored" "CooldownGate" \
  '            /\ cooldown[p] <= now' \
  '            /\ TRUE'
run_async_mutation "event pause ignored" "NoPausedWave" \
  'Wave(f) ==
    /\ eventState = "active"' \
  'Wave(f) ==
    /\ TRUE'
run_async_mutation "claim target ignored" "ClaimsWithinCap" \
  '            /\ Claims(p) < ClaimsPerParticipant' \
  '            /\ TRUE'
run_async_mutation "two active offers" "AtMostOneOfferPerPerson" \
  '            /\ \A t \in Tracks : <<t, p>> \notin offered /\ <<t, p>> \notin claimed' \
  '            /\ TRUE'
run_async_mutation "wave gives one track to two people" "AtMostOneOfferPerTrack" \
  '    /\ \A p, q \in Participants :
         (p /= q /\ f[p] /= NoTrack /\ f[q] /= NoTrack) => f[p] /= f[q]' \
  '    /\ TRUE'
run_async_mutation "wave repeats a seen pair" "NoRepeat" \
  '    /\ <<t, p>> \notin seen' \
  '    /\ TRUE'
run_async_mutation "left or fill-in participant gets an offer" "EligibilityGate" \
  '/\ p \notin Left' \
  '/\ TRUE'
run_async_mutation_in specs/tla/SwapAsyncCooldownMutation.cfg "pair cooldown ignored" "ExpiredPairCooldown" \
  '      [] policy = "after_cooldown" -> pair_cool[t][p] <= now' \
  '      [] policy = "after_cooldown" -> TRUE'
run_async_mutation_in specs/tla/SwapAsyncLastResortMutation.cfg "last-resort guard ignored" "LastResortOnlyNeeded" \
  '      [] policy = "last_resort" -> ~OtherCanTake(t, p)' \
  '      [] policy = "last_resort" -> TRUE'
run_async_mutation "own track offered" "NoOwnOffer" \
  '    /\ Owner[t] /= p' \
  '    /\ TRUE'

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
  echo "TLA+ async nightly model"
  run_tlc specs/tla/SwapAsyncNightly.cfg specs/tla/SwapAsyncNightly.tla
fi
