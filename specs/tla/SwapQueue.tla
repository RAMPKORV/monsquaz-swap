---------------------------- MODULE SwapQueue ----------------------------
\* Design model for the queue: the Ready gate, the claim window, the
\* fixed expiry rule (D-117, D-118), pause/resume, the per-participant claim
\* target, one wave of offers, and a missed edit deadline (D-120).
\*
\* D-117 and D-118 fix the expiry rule: an expiry never pauses or cools down
\* a person, and an expired pair returns only as a last resort, when no other
\* eligible person can take the track. The expiry count only orders the
\* fill-in list, which this model does not cover.
\*
\* The model abstracts the wave selection to any injective assignment from
\* ready participants to eligible tracks. The real `choose_queue_offers` uses
\* a deterministic hash and a maximum matching; every real choice is one of
\* the modelled choices, so a safety invariant that holds here holds there.
\*
\* Boolean history variables record a gate violation at the moment an offer
\* is created. They keep the model finite and let a mutation that removes a
\* guard fail the matching named invariant.
\*
\* R3 M1 (D-121 amendment): a submitted turn can take a newer file only
\* while its track waits. `done` holds the latest submitted pair of each
\* track, `moved` holds the tracks that a later wave gave out, and
\* `bad_replace` records a replacement while another person holds the track.
\*
\* Out of scope: Discord delivery, files, SQLite, wall-clock release times,
\* DST, and reminders. `SwapDelivery.tla` owns delivery. The model uses a
\* bounded logical clock.
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Participants, Tracks, Owner, NoTrack,
          ClaimWindow, ClaimsPerParticipant, MaxTime, AutoSkipGrace,
          Left, FillIns

ASSUME Participants # {}
ASSUME Tracks # {}
ASSUME NoTrack \notin Tracks
ASSUME Owner \in [Tracks -> Participants]
ASSUME ClaimWindow \in Nat
ASSUME ClaimsPerParticipant \in Nat
ASSUME ClaimsPerParticipant >= 1
ASSUME MaxTime \in Nat
ASSUME AutoSkipGrace \in Nat
ASSUME Left \subseteq Participants
ASSUME FillIns \subseteq Participants

\* `self_paused` holds the people who paused themselves. Only a person's own
\* pause makes them not ready; an expiry never does (D-117).
\* `autoSkip` is the host's auto-skip opt-in (D-117). It is fixed for one run;
\* Init explores both values. `decision` holds the claimed pairs with an open
\* host decision after a missed edit deadline. `bad_silent_move` records a
\* track that left a person at a deadline without the opt-in (D-120).
VARIABLES offered, claimed, seen, expired, due, claim_at, self_paused,
          readiness, bad_ready_offer, bad_paused_wave, bad_last_resort,
          eventState, now, autoSkip, decision, bad_silent_move,
          done, moved, bad_replace, pauseBegan, bad_expiry_paused,
          bad_decision_paused, bad_skip_grace, bad_auto_skip_paused

vars == <<offered, claimed, seen, expired, due, claim_at, self_paused,
          readiness, bad_ready_offer, bad_paused_wave, bad_last_resort,
          eventState, now, autoSkip, decision, bad_silent_move,
          done, moved, bad_replace, pauseBegan, bad_expiry_paused,
          bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

\* D-126: every time judgement uses the pause start while the event is paused.
Clock == IF eventState = "paused" THEN pauseBegan ELSE now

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
    /\ autoSkip \in BOOLEAN
    /\ decision = {}
    /\ bad_silent_move = FALSE
    /\ done = {}
    /\ moved = {}
    /\ bad_replace = FALSE
    /\ pauseBegan = 0
    /\ bad_expiry_paused = FALSE
    /\ bad_decision_paused = FALSE
    /\ bad_skip_grace = FALSE
    /\ bad_auto_skip_paused = FALSE

\* The number of tracks that one participant has claimed or skipped after a
\* claim. `seen` is the engine's seen ledger for the queue.
Claims(p) == Cardinality({t \in Tracks : <<t, p>> \in seen})

\* The pairs that the wave assigns. One track per matched participant.
NewOffers(f) ==
    {<<f[p], p>> : p \in {q \in Participants : f[q] /= NoTrack}}

\* The engine's base candidate rule: an active, ready person who holds no
\* active assignment, does not own the track, and has not
\* seen or expired the pair. A fill-in is not a candidate because the queue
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
    /\ moved' = moved \cup {f[p] : p \in {q \in Participants : f[q] /= NoTrack}}
    /\ UNCHANGED <<claimed, seen, expired, claim_at, self_paused, readiness, eventState, now, autoSkip, decision, bad_silent_move, done, bad_replace,
                   pauseBegan, bad_expiry_paused, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

Claim(t, p) ==
    /\ <<t, p>> \in offered
    /\ Clock <= due[t][p]
    /\ offered' = offered \ {<<t, p>>}
    /\ claimed' = claimed \cup {<<t, p>>}
    /\ seen' = seen \cup {<<t, p>>}
    /\ claim_at' = [claim_at EXCEPT ![t][p] = Clock]
    /\ UNCHANGED <<expired, due, self_paused, readiness,
                   bad_ready_offer, bad_paused_wave, bad_last_resort,
                   eventState, now, autoSkip, decision, bad_silent_move, done, moved, bad_replace,
                   pauseBegan, bad_expiry_paused, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

\* D-117: an expiry records the pair and nothing else. It never pauses the
\* person and starts no cooldown. The track goes back to the pool.
Expire(t, p) ==
    /\ <<t, p>> \in offered
    /\ eventState = "active"
    /\ now >= due[t][p]
    /\ offered' = offered \ {<<t, p>>}
    /\ expired' = expired \cup {<<t, p>>}
    /\ bad_expiry_paused' = (bad_expiry_paused \/ eventState /= "active")
    /\ UNCHANGED <<claimed, seen, due, claim_at, self_paused, readiness,
                   bad_ready_offer, bad_paused_wave, bad_last_resort,
                   eventState, now, autoSkip, decision, bad_silent_move, done, moved,
                   bad_replace, pauseBegan, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

\* A pre-claim skip is not seen. The pair can return through a later wave.
SkipBefore(t, p) ==
    /\ <<t, p>> \in offered
    /\ offered' = offered \ {<<t, p>>}
    /\ UNCHANGED <<claimed, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, now, autoSkip, decision, bad_silent_move, done, moved, bad_replace,
                   pauseBegan, bad_expiry_paused, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

\* A submission ends the turn. A late file also counts while the host
\* decision is open (D-120), and it closes the decision.
Submit(t, p) ==
    /\ <<t, p>> \in claimed
    /\ claimed' = claimed \ {<<t, p>>}
    /\ decision' = decision \ {<<t, p>>}
    /\ done' = {pair \in done : pair[1] /= t} \cup {<<t, p>>}
    /\ moved' = moved \ {t}
    /\ UNCHANGED <<offered, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, now, autoSkip, bad_silent_move, bad_replace,
                   pauseBegan, bad_expiry_paused, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

\* R3 M1: a newer file for a submitted turn. The engine refuses it once a
\* later turn exists on the track, in any state. The history flag records a
\* replacement while another person has the track offered or claimed.
Resubmit(t, p) ==
    /\ <<t, p>> \in done
    /\ t \notin moved
    /\ bad_replace' = (bad_replace \/
         (\E q \in Participants : <<t, q>> \in offered \/ <<t, q>> \in claimed))
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer,
                   bad_paused_wave, bad_last_resort, eventState, now, autoSkip, decision, bad_silent_move,
                   done, moved, pauseBegan, bad_expiry_paused, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

\* A skip after the claim is a seen pair. It counts toward the claim target.
SkipAfter(t, p) ==
    /\ <<t, p>> \in claimed
    /\ claimed' = claimed \ {<<t, p>>}
    /\ decision' = decision \ {<<t, p>>}
    /\ UNCHANGED <<offered, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, now, autoSkip, bad_silent_move, done, moved, bad_replace,
                   pauseBegan, bad_expiry_paused, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

\* D-120: the edit deadline of a claimed turn passed. The turn becomes
\* overdue and a host decision opens. The track stays with the person. The
\* model has no separate edit window, so any tick after the claim can be the
\* deadline.
Deadline(t, p) ==
    /\ <<t, p>> \in claimed
    /\ <<t, p>> \notin decision
    /\ eventState = "active"
    /\ now > claim_at[t][p]
    /\ decision' = decision \cup {<<t, p>>}
    /\ bad_decision_paused' = (bad_decision_paused \/ eventState /= "active")
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer,
                   bad_paused_wave, bad_last_resort, eventState, now, autoSkip, bad_silent_move, done, moved,
                   bad_replace, pauseBegan, bad_expiry_paused, bad_skip_grace, bad_auto_skip_paused>>

\* MSW-280, D-120: only with the host's auto-skip opt-in, the grace after the
\* deadline ends the turn. Seen means seen: the pair stays in the ledger and
\* counts against the claim target, and the track returns to the pool for the
\* next wave. The model lets any later tick end the grace. A paused event
\* skips nothing; the history flag records a skip that ran while paused
\* (D-126).
MissClaimed(t, p) ==
    /\ autoSkip
    /\ eventState = "active"
    /\ <<t, p>> \in decision
    /\ now >= claim_at[t][p] + AutoSkipGrace
    /\ claimed' = claimed \ {<<t, p>>}
    /\ decision' = decision \ {<<t, p>>}
    /\ bad_silent_move' = (bad_silent_move \/ ~autoSkip)
    /\ bad_skip_grace' = (bad_skip_grace \/ now < claim_at[t][p] + AutoSkipGrace)
    /\ bad_auto_skip_paused' = (bad_auto_skip_paused \/ eventState /= "active")
    /\ UNCHANGED <<offered, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, now, autoSkip, done, moved, bad_replace,
                   pauseBegan, bad_expiry_paused, bad_decision_paused>>

\* The host extends the turn: the decision closes and the person keeps the
\* track. The model has no edit window, so a later tick can miss the moved
\* deadline and open a new decision.
HostExtend(t, p) ==
    /\ <<t, p>> \in decision
    /\ decision' = decision \ {<<t, p>>}
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer,
                   bad_paused_wave, bad_last_resort, eventState, now, autoSkip, bad_silent_move, done, moved, bad_replace,
                   pauseBegan, bad_expiry_paused, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

\* The host skips the turn: the pair stays seen and the track goes back to
\* the queue.
HostSkip(t, p) ==
    /\ <<t, p>> \in decision
    /\ claimed' = claimed \ {<<t, p>>}
    /\ decision' = decision \ {<<t, p>>}
    /\ UNCHANGED <<offered, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer, bad_paused_wave,
                   bad_last_resort, eventState, now, autoSkip, bad_silent_move, done, moved, bad_replace,
                   pauseBegan, bad_expiry_paused, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

Pause(p) ==
    /\ readiness[p] = "ready"
    /\ readiness' = [readiness EXCEPT ![p] = "paused"]
    /\ self_paused' = self_paused \cup {p}
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at,
                   bad_ready_offer, bad_paused_wave, bad_last_resort,
                   eventState, now, autoSkip, decision, bad_silent_move, done, moved, bad_replace,
                   pauseBegan, bad_expiry_paused, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

Resume(p) ==
    /\ readiness[p] = "paused"
    /\ readiness' = [readiness EXCEPT ![p] = "ready"]
    /\ self_paused' = self_paused \ {p}
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at,
                   bad_ready_offer, bad_paused_wave, bad_last_resort,
                   eventState, now, autoSkip, decision, bad_silent_move, done, moved, bad_replace,
                   pauseBegan, bad_expiry_paused, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

EventPause ==
    /\ eventState = "active"
    /\ eventState' = "paused"
    /\ pauseBegan' = now
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer,
                   bad_paused_wave, bad_last_resort, now, autoSkip, decision, bad_silent_move, done, moved,
                   bad_replace, bad_expiry_paused, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

EventResume ==
    LET shift == now - pauseBegan
    IN  /\ eventState = "paused"
        /\ eventState' = "active"
        /\ due' = [t \in Tracks |->
                      [p \in Participants |-> due[t][p] + shift]]
        /\ claim_at' = [t \in Tracks |->
                           [p \in Participants |-> claim_at[t][p] + shift]]
        /\ pauseBegan' = 0
        /\ UNCHANGED <<offered, claimed, seen, expired, self_paused, readiness, bad_ready_offer,
                       bad_paused_wave, bad_last_resort, now, autoSkip, decision, bad_silent_move,
                       done, moved, bad_replace, bad_expiry_paused, bad_decision_paused,
                       bad_skip_grace, bad_auto_skip_paused>>

Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<offered, claimed, seen, expired, due, claim_at, self_paused, readiness, bad_ready_offer,
                   bad_paused_wave, bad_last_resort, eventState, autoSkip, decision, bad_silent_move, done, moved, bad_replace,
                   pauseBegan, bad_expiry_paused, bad_decision_paused, bad_skip_grace, bad_auto_skip_paused>>

Next ==
    \/ \E f \in [Participants -> Tracks \cup {NoTrack}] : Wave(f)
    \/ \E t \in Tracks, p \in Participants : Claim(t, p)
    \/ \E t \in Tracks, p \in Participants : Expire(t, p)
    \/ \E t \in Tracks, p \in Participants : SkipBefore(t, p)
    \/ \E t \in Tracks, p \in Participants : Submit(t, p)
    \/ \E t \in Tracks, p \in Participants : Resubmit(t, p)
    \/ \E t \in Tracks, p \in Participants : SkipAfter(t, p)
    \/ \E t \in Tracks, p \in Participants : Deadline(t, p)
    \/ \E t \in Tracks, p \in Participants : MissClaimed(t, p)
    \/ \E t \in Tracks, p \in Participants : HostExtend(t, p)
    \/ \E t \in Tracks, p \in Participants : HostSkip(t, p)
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
    /\ autoSkip \in BOOLEAN
    /\ decision \subseteq Tracks \X Participants
    /\ bad_silent_move \in BOOLEAN
    /\ done \subseteq Tracks \X Participants
    /\ moved \subseteq Tracks
    /\ bad_replace \in BOOLEAN
    /\ pauseBegan \in Nat
    /\ pauseBegan <= now
    /\ bad_expiry_paused \in BOOLEAN
    /\ bad_decision_paused \in BOOLEAN
    /\ bad_skip_grace \in BOOLEAN
    /\ bad_auto_skip_paused \in BOOLEAN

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

\* D-120: an open host decision holds the track. The person keeps it until
\* the host decides, a file arrives, or the auto-skip grace ends.
DecisionHoldsTrack == decision \subseteq claimed

\* Invariant 5: without the auto-skip opt-in, a deadline never moves a track.
NoSilentMove == ~bad_silent_move

\* R3 M1, D-121 amendment: the next holder edits the stored file. A newer
\* file never replaces it while another person has the track.
NoReplaceAfterMove == ~bad_replace

\* D-126: a pause never expires an offer, opens a host decision, or lets the
\* auto-skip run. The clock waits.
NoExpiryWhilePaused == ~bad_expiry_paused

NoDecisionWhilePaused == ~bad_decision_paused

\* D-117/D-120: the auto-skip waits for the host grace after the deadline.
AutoSkipAfterGrace == ~bad_skip_grace

\* D-126: a pause also freezes the auto-skip. The real system never skips a
\* turn while the event is paused.
NoAutoSkipWhilePaused == ~bad_auto_skip_paused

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
    /\ DecisionHoldsTrack
    /\ NoSilentMove
    /\ NoReplaceAfterMove
    /\ NoExpiryWhilePaused
    /\ NoDecisionWhilePaused
    /\ AutoSkipAfterGrace
    /\ NoAutoSkipWhilePaused
=============================================================================
