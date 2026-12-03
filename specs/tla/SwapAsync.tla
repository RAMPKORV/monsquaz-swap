---------------------------- MODULE SwapAsync ----------------------------
\* Design model for the async queue: the Ready gate, the claim window, the
\* fixed expiry rule (D-117, D-118), pause/resume, the per-participant claim
\* target, and one wave of offers.
\*
\* D-117 and D-118 fix the expiry rule: an expiry never pauses or cools down
\* a person, and an expired pair returns only as a last resort, when no other
\* eligible person can take the track. The expiry count only orders the
\* fill-in list, which this model does not cover.
\*
\* The model abstracts the wave selection to any injective assignment from
\* ready participants to eligible tracks. The real `choose_async_offers` uses
\* a deterministic hash and a maximum matching; every real choice is one of
\* the modelled choices, so a safety invariant that holds here holds there.
\*
\* Boolean history variables record a gate violation at the moment an offer
\* is created. They keep the model finite and let a mutation that removes a
\* guard fail the matching named invariant.
\*
\* Out of scope: Discord delivery, files, SQLite, wall-clock release times,
\* DST, and reminders. `SwapDelivery.tla` owns delivery. The model uses a
\* bounded logical clock.
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Participants, Tracks, Owner, NoTrack,
          ClaimWindow, ClaimsPerParticipant, MaxTime,
          Left, FillIns

ASSUME Participants # {}
ASSUME Tracks # {}
ASSUME NoTrack \notin Tracks
ASSUME Owner \in [Tracks -> Participants]
ASSUME ClaimWindow \in Nat
ASSUME ClaimsPerParticipant \in Nat
ASSUME ClaimsPerParticipant >= 1
ASSUME MaxTime \in Nat
ASSUME Left \subseteq Participants
ASSUME FillIns \subseteq Participants

\* `self_paused` holds the people who paused themselves. Only a person's own
\* pause makes them not ready; an expiry never does (D-117).
VARIABLES offered, claimed, seen, expired, due, claim_at, self_paused,
          readiness, bad_ready_offer, bad_paused_wave, bad_last_resort,
          eventState, now

vars == <<offered, claimed, seen, expired, due, claim_at, self_paused,
          readiness, bad_ready_offer, bad_paused_wave, bad_last_resort,
          eventState, now>>

Init ==
    /\ offered = {}
    /\ claimed = {}
    /\ seen = {}
    /\ expired = {}
    /\ due = [t \in Tracks |-> [p \in Participants |-> 0]]
    /\ claim_at = [t \in Tracks |-> [p \in Participants |-> 0]]
    /\ self_paused = {}
    /\ readiness = [p \in Participants |-> "ready"]
    /\ bad_ready_offer = FALSE
    /\ bad_paused_wave = FALSE
    /\ bad_last_resort = FALSE
    /\ eventState = "active"
    /\ now = 0

\* The number of tracks that one participant has claimed or skipped after a
\* claim. `seen` is the engine's seen ledger for the async queue.
Claims(p) == Cardinality({t \in Tracks : <<t, p>> \in seen})

\* The pairs that the wave assigns. One track per matched participant.
NewOffers(f) ==
    {<<f[p], p>> : p \in {q \in Participants : f[q] /= NoTrack}}

\* The engine's base candidate rule: an active, ready person who holds no
\* active assignment, does not own the track, and has not
\* seen or expired the pair. A fill-in is not a candidate because the async
\* queue admits role Participant only. A person at the claim target is not a
\* candidate (MSW-153).
OtherCanTake(t, p) ==
    \E q \in Participants :
        /\ q /= p
        /\ q \notin Left
        /\ q \notin FillIns
        /\ readiness[q] = "ready"
        /\ Claims(q) < ClaimsPerParticipant
        /\ \A u \in Tracks : <<u, q>> \notin offered /\ <<u, q>> \notin claimed
        /\ Owner[t] /= q
        /\ <<t, q>> \notin seen
        /\ <<t, q>> \notin expired

\* D-118: an expired pair comes back only as a last resort.
ReofferAllowed(t, p) == ~OtherCanTake(t, p)

Eligible(p, t) ==
    /\ Owner[t] /= p
    /\ <<t, p>> \notin seen
    /\ (<<t, p>> \notin expired \/ ReofferAllowed(t, p))

\* One release wave. The host or the worker picks an injective assignment.
\* Every matched participant is active, ready, under the claim target, and holds no active assignment. Every track is eligible and
\* has no active holder.
Wave(f) ==
    /\ eventState = "active"
    /\ f \in [Participants -> Tracks \cup {NoTrack}]
    /\ \A p \in Participants :
         (f[p] /= NoTrack) =>
           (/\ p \notin Left
            /\ p \notin FillIns
            /\ readiness[p] = "ready"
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
             pair \in expired /\ OtherCanTake(pair[1], pair[2])))
    /\ UNCHANGED <<claimed, seen, expired, claim_at, self_paused, readiness, eventState, now>>

Claim(t, p) ==
    /\ <<t, p>> \in offered
    /\ now <= due[t][p]
    /\ offered' = offered \ {<<t, p>>}
    /\ claimed' = claimed \cup {<<t, p>>}
    /\ seen' = seen \cup {<<t, p>>}
    /\ claim_at' = [claim_at EXCEPT ![t][p] = now]
    /\ UNCHANGED <<expired, due, self_paused, readiness,
                   bad_ready_offer, bad_paused_wave, bad_last_resort,
                   eventState, now>>

\* D-117: an expiry records the pair and nothing else. It never pauses the
\* person and starts no cooldown. The track goes back to the pool.
Expire(t, p) ==
    /\ <<t, p>> \in offered
    /\ now >= due[t][p]
    /\ offered' = offered \ {<<t, p>>}
    /\ expired' = expired \cup {<<t, p>>}
    /\ UNCHANGED <<claimed, seen, due, claim_at, self_paused, readiness,
                   bad_ready_offer, bad_paused_wave, bad_last_resort,
                   eventState, now>>

\* A pre-claim skip is not seen. The pair can return through a later wave.
SkipBefore(t, p) ==
    /\ <<t, p>> \in offered
    /\ offered' = offered \ {<<t, p>>}
    /\ UNCHANGED <<claimed, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, now>>

Submit(t, p) ==
    /\ <<t, p>> \in claimed
    /\ claimed' = claimed \ {<<t, p>>}
    /\ UNCHANGED <<offered, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, now>>

\* A skip after the claim is a seen pair. It counts toward the claim target.
SkipAfter(t, p) ==
    /\ <<t, p>> \in claimed
    /\ claimed' = claimed \ {<<t, p>>}
    /\ UNCHANGED <<offered, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, now>>

\* MSW-280, S12: the edit deadline of a claimed turn passed. Seen means seen:
\* the pair stays in the ledger and counts against the claim target, and the
\* track returns to the pool for the next wave. The model has no separate edit
\* window, so any tick after the claim can be the deadline.
MissClaimed(t, p) ==
    /\ <<t, p>> \in claimed
    /\ now > claim_at[t][p]
    /\ claimed' = claimed \ {<<t, p>>}
    /\ UNCHANGED <<offered, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, now>>

Pause(p) ==
    /\ readiness[p] = "ready"
    /\ readiness' = [readiness EXCEPT ![p] = "paused"]
    /\ self_paused' = self_paused \cup {p}
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at,
                   bad_ready_offer, bad_paused_wave, bad_last_resort,
                   eventState, now>>

Resume(p) ==
    /\ readiness[p] = "paused"
    /\ readiness' = [readiness EXCEPT ![p] = "ready"]
    /\ self_paused' = self_paused \ {p}
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at,
                   bad_ready_offer, bad_paused_wave, bad_last_resort,
                   eventState, now>>

EventPause ==
    /\ eventState = "active"
    /\ eventState' = "paused"
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer,
                   bad_paused_wave, bad_last_resort, now>>

EventResume ==
    /\ eventState = "paused"
    /\ eventState' = "active"
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer,
                   bad_paused_wave, bad_last_resort, now>>

Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer,
                   bad_paused_wave, bad_last_resort, eventState>>

Next ==
    \/ \E f \in [Participants -> Tracks \cup {NoTrack}] : Wave(f)
    \/ \E t \in Tracks, p \in Participants : Claim(t, p)
    \/ \E t \in Tracks, p \in Participants : Expire(t, p)
    \/ \E t \in Tracks, p \in Participants : SkipBefore(t, p)
    \/ \E t \in Tracks, p \in Participants : Submit(t, p)
    \/ \E t \in Tracks, p \in Participants : SkipAfter(t, p)
    \/ \E t \in Tracks, p \in Participants : MissClaimed(t, p)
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
    /\ self_paused \subseteq Participants
    /\ readiness \in [Participants -> {"ready", "paused"}]
    /\ bad_ready_offer \in BOOLEAN
    /\ bad_paused_wave \in BOOLEAN
    /\ bad_last_resort \in BOOLEAN
    /\ eventState \in {"active", "paused"}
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
\* participant. The engine dispatch skips a participant at the cap (MSW-153).
ClaimsWithinCap ==
    \A p \in Participants : Claims(p) <= ClaimsPerParticipant

\* The Ready gate. A later pause does not close an existing offer, so the
\* history flag records a violation at the moment the offer is created.
ReadyGate == ~bad_ready_offer

EligibilityGate ==
    \A t \in Tracks, p \in Participants :
        <<t, p>> \in offered => (p \notin Left /\ p \notin FillIns)

\* An offer is created only while the event is Active. Existing offers may
\* stay open when the host pauses the event.
NoPausedWave == ~bad_paused_wave

ClaimWithinWindow ==
    \A t \in Tracks, p \in Participants :
        <<t, p>> \in seen => claim_at[t][p] <= due[t][p]

\* D-118: an expired pair returns only when no other eligible person can
\* take the track at the moment of the offer.
LastResortOnlyNeeded == ~bad_last_resort

\* D-117: only a person's own pause makes them not ready. An expiry never
\* pauses anyone.
NoExpiryPause ==
    \A p \in Participants : readiness[p] = "paused" => p \in self_paused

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
    /\ NoPausedWave
    /\ ClaimWithinWindow
    /\ LastResortOnlyNeeded
    /\ NoExpiryPause
=============================================================================
