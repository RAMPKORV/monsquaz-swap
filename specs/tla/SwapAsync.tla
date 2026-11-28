---------------------------- MODULE SwapAsync ----------------------------
\* Design model for the async queue: the Ready gate, the claim window, the
\* expiry ban and cooldown, pause/resume, the re-offer policy (never,
\* after-cooldown, last-resort), the per-participant claim target, and one
\* wave of offers.
\*
\* The model abstracts the wave selection to any injective assignment from
\* ready participants to eligible tracks. The real `choose_async_offers` uses
\* a deterministic hash and a maximum matching; every real choice is one of
\* the modelled choices, so a safety invariant that holds here holds there.
\*
\* Three boolean history variables record a gate violation at the moment an
\* offer is created. They keep the model finite and let a mutation that
\* removes a guard fail the matching named invariant.
\*
\* Out of scope: Discord delivery, files, SQLite, wall-clock release times,
\* DST, reminders, the host-decides re-offer path, and the non-default expiry
\* presets. `SwapDelivery.tla` owns delivery. The model uses a bounded logical
\* clock.
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Participants, Tracks, Owner, NoTrack,
          ClaimWindow, Cooldown, ClaimsPerParticipant, MaxTime,
          Left, FillIns, PolicySet

ASSUME Participants # {}
ASSUME Tracks # {}
ASSUME NoTrack \notin Tracks
ASSUME Owner \in [Tracks -> Participants]
ASSUME ClaimWindow \in Nat
ASSUME Cooldown \in Nat
ASSUME ClaimsPerParticipant \in Nat
ASSUME ClaimsPerParticipant >= 1
ASSUME MaxTime \in Nat
ASSUME Left \subseteq Participants
ASSUME FillIns \subseteq Participants

Policies == {"never", "after_cooldown", "last_resort"}
ASSUME PolicySet \subseteq Policies
ASSUME PolicySet # {}

VARIABLES offered, claimed, seen, expired, due, claim_at, pair_cool,
          cooldown, strikes, readiness, bad_ready_offer, bad_paused_wave,
          bad_last_resort, eventState, policy, now

vars == <<offered, claimed, seen, expired, due, claim_at, pair_cool,
          cooldown, strikes, readiness, bad_ready_offer, bad_paused_wave,
          bad_last_resort, eventState, policy, now>>

Init ==
    /\ offered = {}
    /\ claimed = {}
    /\ seen = {}
    /\ expired = {}
    /\ due = [t \in Tracks |-> [p \in Participants |-> 0]]
    /\ claim_at = [t \in Tracks |-> [p \in Participants |-> 0]]
    /\ pair_cool = [t \in Tracks |-> [p \in Participants |-> 0]]
    /\ cooldown = [p \in Participants |-> 0]
    /\ strikes = [p \in Participants |-> 0]
    /\ readiness = [p \in Participants |-> "ready"]
    /\ bad_ready_offer = FALSE
    /\ bad_paused_wave = FALSE
    /\ bad_last_resort = FALSE
    /\ eventState = "active"
    /\ policy \in PolicySet
    /\ now = 0

\* The number of tracks that one participant has claimed or skipped after a
\* claim. `seen` is the engine's seen ledger for the async queue.
Claims(p) == Cardinality({t \in Tracks : <<t, p>> \in seen})

\* The pairs that the wave assigns. One track per matched participant.
NewOffers(f) ==
    {<<f[p], p>> : p \in {q \in Participants : f[q] /= NoTrack}}

\* The engine's base candidate rule: an active, ready person who is not in
\* cooldown, holds no active assignment, does not own the track, and has not
\* seen or expired the pair. A fill-in is not a candidate because the async
\* queue admits role Participant only. The rule does not apply the claim
\* target; `ClaimsWithinCap` records that separate known code gap.
OtherCanTake(t, p) ==
    \E q \in Participants :
        /\ q /= p
        /\ q \notin Left
        /\ q \notin FillIns
        /\ readiness[q] = "ready"
        /\ cooldown[q] <= now
        /\ \A u \in Tracks : <<u, q>> \notin offered /\ <<u, q>> \notin claimed
        /\ Owner[t] /= q
        /\ <<t, q>> \notin seen
        /\ <<t, q>> \notin expired

\* Whether the selected re-offer policy allows an expired pair back.
ReofferAllowed(t, p) ==
    CASE policy = "never" -> FALSE
      [] policy = "after_cooldown" -> pair_cool[t][p] <= now
      [] policy = "last_resort" -> ~OtherCanTake(t, p)
      [] OTHER -> FALSE

Eligible(p, t) ==
    /\ Owner[t] /= p
    /\ <<t, p>> \notin seen
    /\ (<<t, p>> \notin expired \/ ReofferAllowed(t, p))

\* One release wave. The host or the worker picks an injective assignment.
\* Every matched participant is active, ready, outside cooldown, under the
\* claim target, and holds no active assignment. Every track is eligible and
\* has no active holder.
Wave(f) ==
    /\ eventState = "active"
    /\ f \in [Participants -> Tracks \cup {NoTrack}]
    /\ \A p \in Participants :
         (f[p] /= NoTrack) =>
           (/\ p \notin Left
            /\ p \notin FillIns
            /\ readiness[p] = "ready"
            /\ cooldown[p] <= now
            /\ Claims(p) < ClaimsPerParticipant
            /\ \A t \in Tracks : <<t, p>> \notin offered /\ <<t, p>> \notin claimed
            /\ \A q \in Participants :
                 <<f[p], q>> \notin offered /\ <<f[p], q>> \notin claimed
            /\ Eligible(p, f[p]))
    /\ \A p, q \in Participants :
         (p /= q /\ f[p] /= NoTrack /\ f[q] /= NoTrack) => f[p] /= f[q]
    /\ offered' = offered \cup NewOffers(f)
    /\ due' = [t \in Tracks |->
         [p \in Participants |->
             IF <<t, p>> \in NewOffers(f)
             THEN now + ClaimWindow
             ELSE due[t][p]]]
    /\ bad_ready_offer' = (bad_ready_offer \/
         (\E pair \in NewOffers(f) : readiness[pair[2]] /= "ready"))
    /\ bad_paused_wave' = (bad_paused_wave \/
         (eventState /= "active" /\ NewOffers(f) /= {}))
    /\ bad_last_resort' = (bad_last_resort \/
         (\E pair \in NewOffers(f) :
             policy = "last_resort" /\ pair \in expired /\
                 OtherCanTake(pair[1], pair[2])))
    /\ UNCHANGED <<claimed, seen, expired, claim_at, pair_cool, cooldown,
                   strikes, readiness, eventState, policy, now>>

Claim(t, p) ==
    /\ <<t, p>> \in offered
    /\ now <= due[t][p]
    /\ offered' = offered \ {<<t, p>>}
    /\ claimed' = claimed \cup {<<t, p>>}
    /\ seen' = seen \cup {<<t, p>>}
    /\ claim_at' = [claim_at EXCEPT ![t][p] = now]
    /\ UNCHANGED <<expired, due, pair_cool, cooldown, strikes, readiness,
                   bad_ready_offer, bad_paused_wave, bad_last_resort,
                   eventState, policy, now>>

\* The first expiry starts the participant cooldown and the pair cooldown.
\* The second expiry pauses the participant and clears both cooldowns, as the
\* default strike-and-cooldown preset does.
Expire(t, p) ==
    /\ <<t, p>> \in offered
    /\ now >= due[t][p]
    /\ offered' = offered \ {<<t, p>>}
    /\ expired' = expired \cup {<<t, p>>}
    /\ strikes' = [strikes EXCEPT ![p] = IF strikes[p] = 0 THEN 1 ELSE 2]
    /\ cooldown' = [cooldown EXCEPT ![p] =
         IF strikes[p] = 0 THEN now + Cooldown ELSE 0]
    /\ pair_cool' = [pair_cool EXCEPT ![t][p] =
         IF strikes[p] = 0 THEN now + Cooldown ELSE 0]
    /\ readiness' = [readiness EXCEPT ![p] =
         IF strikes[p] = 0 THEN readiness[p] ELSE "paused"]
    /\ UNCHANGED <<claimed, seen, due, claim_at, bad_ready_offer,
                   bad_paused_wave, bad_last_resort, eventState, policy, now>>

\* A pre-claim skip is not seen. The pair can return through a later wave.
SkipBefore(t, p) ==
    /\ <<t, p>> \in offered
    /\ offered' = offered \ {<<t, p>>}
    /\ UNCHANGED <<claimed, seen, expired, due, claim_at, pair_cool, cooldown,
                   strikes, readiness, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, policy, now>>

Submit(t, p) ==
    /\ <<t, p>> \in claimed
    /\ claimed' = claimed \ {<<t, p>>}
    /\ UNCHANGED <<offered, seen, expired, due, claim_at, pair_cool, cooldown,
                   strikes, readiness, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, policy, now>>

\* A skip after the claim is a seen pair. It counts toward the claim target.
SkipAfter(t, p) ==
    /\ <<t, p>> \in claimed
    /\ claimed' = claimed \ {<<t, p>>}
    /\ UNCHANGED <<offered, seen, expired, due, claim_at, pair_cool, cooldown,
                   strikes, readiness, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, policy, now>>

Pause(p) ==
    /\ readiness[p] = "ready"
    /\ readiness' = [readiness EXCEPT ![p] = "paused"]
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, pair_cool,
                   cooldown, strikes, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, policy, now>>

\* A resume clears the expiry strikes and the participant cooldown. The pair
\* cooldown stays, because the expired-pair row outlives the expiry state.
Resume(p) ==
    /\ (readiness[p] = "paused" \/ strikes[p] > 0 \/ cooldown[p] > 0)
    /\ readiness' = [readiness EXCEPT ![p] = "ready"]
    /\ strikes' = [strikes EXCEPT ![p] = 0]
    /\ cooldown' = [cooldown EXCEPT ![p] = 0]
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, pair_cool,
                   bad_ready_offer, bad_paused_wave, bad_last_resort,
                   eventState, policy, now>>

EventPause ==
    /\ eventState = "active"
    /\ eventState' = "paused"
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, pair_cool,
                   cooldown, strikes, readiness, bad_ready_offer,
                   bad_paused_wave, bad_last_resort, policy, now>>

EventResume ==
    /\ eventState = "paused"
    /\ eventState' = "active"
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, pair_cool,
                   cooldown, strikes, readiness, bad_ready_offer,
                   bad_paused_wave, bad_last_resort, policy, now>>

Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, pair_cool,
                   cooldown, strikes, readiness, bad_ready_offer,
                   bad_paused_wave, bad_last_resort, eventState, policy>>

Next ==
    \/ \E f \in [Participants -> Tracks \cup {NoTrack}] : Wave(f)
    \/ \E t \in Tracks, p \in Participants : Claim(t, p)
    \/ \E t \in Tracks, p \in Participants : Expire(t, p)
    \/ \E t \in Tracks, p \in Participants : SkipBefore(t, p)
    \/ \E t \in Tracks, p \in Participants : Submit(t, p)
    \/ \E t \in Tracks, p \in Participants : SkipAfter(t, p)
    \/ \E p \in Participants : Pause(p)
    \/ \E p \in Participants : Resume(p)
    \/ EventPause
    \/ EventResume
    \/ Tick

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ offered \subseteq Tracks \X Participants
    /\ claimed \subseteq Tracks \X Participants
    /\ seen \subseteq Tracks \X Participants
    /\ expired \subseteq Tracks \X Participants
    /\ due \in [Tracks -> [Participants -> Nat]]
    /\ claim_at \in [Tracks -> [Participants -> Nat]]
    /\ pair_cool \in [Tracks -> [Participants -> Nat]]
    /\ cooldown \in [Participants -> Nat]
    /\ strikes \in [Participants -> 0 .. 2]
    /\ readiness \in [Participants -> {"ready", "paused"}]
    /\ bad_ready_offer \in BOOLEAN
    /\ bad_paused_wave \in BOOLEAN
    /\ bad_last_resort \in BOOLEAN
    /\ eventState \in {"active", "paused"}
    /\ policy \in PolicySet
    /\ now \in Nat

\* A seen pair is never offered again, and a pair is seen only by a claim or
\* a skip after the claim. A pre-claim skip does not count.
NoRepeat == offered \cap seen = {}

NoOwnOffer ==
    \A t \in Tracks, p \in Participants :
        <<t, p>> \in offered => Owner[t] /= p

AtMostOneOfferPerTrack ==
    \A t \in Tracks :
        Cardinality({p \in Participants : <<t, p>> \in offered}) <= 1

AtMostOneOfferPerPerson ==
    \A p \in Participants :
        Cardinality({t \in Tracks : <<t, p>> \in offered}) <= 1

AtMostOneActivePerPerson ==
    \A p \in Participants :
        Cardinality({t \in Tracks :
            <<t, p>> \in offered \/ <<t, p>> \in claimed}) <= 1

AtMostOneClaimPerTrack ==
    \A t \in Tracks :
        Cardinality({p \in Participants : <<t, p>> \in claimed}) <= 1

\* REQ-ASYNC-004: a capped event exposes at most the claim target to each
\* participant. The engine dispatch does not enforce this target yet; see the
\* known code gap in docs/FORMAL_METHODS.md.
ClaimsWithinCap ==
    \A p \in Participants : Claims(p) <= ClaimsPerParticipant

\* The Ready gate. A later pause does not close an existing offer, so the
\* history flag records a violation at the moment the offer is created.
ReadyGate == ~bad_ready_offer

EligibilityGate ==
    \A t \in Tracks, p \in Participants :
        <<t, p>> \in offered => (p \notin Left /\ p \notin FillIns)

CooldownGate ==
    \A t \in Tracks, p \in Participants :
        <<t, p>> \in offered => cooldown[p] <= now

\* An offer is created only while the event is Active. Existing offers may
\* stay open when the host pauses the event.
NoPausedWave == ~bad_paused_wave

ClaimWithinWindow ==
    \A t \in Tracks, p \in Participants :
        <<t, p>> \in seen => claim_at[t][p] <= due[t][p]

\* Under `never`, the expired pair is banned for the rest of the event.
NoExpiredReoffer ==
    (policy = "never") => (offered \cap expired = {})

\* Under `after_cooldown`, the pair returns only when its cooldown is over.
ExpiredPairCooldown ==
    (policy = "after_cooldown") =>
        \A t \in Tracks, p \in Participants :
            (<<t, p>> \in offered /\ <<t, p>> \in expired) =>
                now >= pair_cool[t][p]

\* Under `last_resort`, the pair returns only when no other eligible person
\* can take the track at the moment of the offer.
LastResortOnlyNeeded ==
    (policy = "last_resort") => ~bad_last_resort

Inv ==
    /\ TypeOK
    /\ NoRepeat
    /\ NoOwnOffer
    /\ AtMostOneOfferPerTrack
    /\ AtMostOneOfferPerPerson
    /\ AtMostOneActivePerPerson
    /\ AtMostOneClaimPerTrack
    /\ ClaimsWithinCap
    /\ ReadyGate
    /\ EligibilityGate
    /\ CooldownGate
    /\ NoPausedWave
    /\ ClaimWithinWindow
    /\ NoExpiredReoffer
    /\ ExpiredPairCooldown
    /\ LastResortOnlyNeeded
=============================================================================
