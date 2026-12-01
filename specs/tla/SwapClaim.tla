---------------------------- MODULE SwapClaim ----------------------------
\* Design model for the classic claim, offer, custody, and expiry rules.
\* It checks the core safety invariants for a small finite roster. It does
\* not model files, Discord, SQLite, the UI, or real time. It models the
\* default re-offer setting `never`; the other re-offer options are out of
\* scope (MSW-085).
EXTENDS Naturals, Integers, FiniteSets, TLC

\* The @type comments are for Apalache (MSW-108). TLC ignores them.
CONSTANTS
    \* @type: Set(Str);
    Participants,
    \* @type: Set(Str);
    Tracks,
    \* @type: Str -> Str;
    Owner,
    \* @type: Str;
    NoOne,
    \* @type: Int;
    ClaimWindow,
    \* @type: Int;
    MaxTime

ASSUME Participants # {}
ASSUME Tracks # {}
ASSUME NoOne \notin Participants
ASSUME Owner \in [Tracks -> Participants]
ASSUME ClaimWindow \in Nat
ASSUME MaxTime \in Nat

VARIABLES
    \* @type: Str -> (Str -> Str);
    phase,
    \* @type: Set(<<Str, Str>>);
    seen,
    \* @type: Set(<<Str, Str>>);
    banned,
    \* @type: Str -> Str;
    holder,
    \* @type: Str -> (Str -> Int);
    due,
    \* @type: Int;
    now,
    \* Pairs the host resolved after their deadline (MSW-201).
    \* @type: Set(<<Str, Str>>);
    late,
    \* The host paused the event, so the event clock waits (MSW-113).
    \* @type: Bool;
    paused,
    \* The event time when the pause began.
    \* @type: Int;
    pauseBegan,
    \* Pairs that an expiry removed while the event was paused. The real
    \* system never adds a pair here; the mutation does, and the invariant
    \* catches it.
    \* @type: Set(<<Str, Str>>);
    expiredWhilePaused

vars == <<phase, seen, banned, holder, due, now, late, paused, pauseBegan,
          expiredWhilePaused>>

Init ==
    /\ phase = [t \in Tracks |-> [p \in Participants |-> "idle"]]
    /\ seen = {}
    /\ banned = {}
    /\ holder = [t \in Tracks |-> NoOne]
    /\ due = [t \in Tracks |-> [p \in Participants |-> 0]]
    /\ now = 0
    /\ late = {}
    /\ paused = FALSE
    /\ pauseBegan = 0
    /\ expiredWhilePaused = {}

Offer(t, p) ==
    /\ phase[t][p] = "idle"
    /\ holder[t] = NoOne
    /\ p /= Owner[t]
    /\ \A other \in Participants : phase[t][other] /= "offered"
    /\ \A other \in Tracks : phase[other][p] /= "offered"
    /\ \A other \in Tracks : holder[other] /= p
    /\ <<t, p>> \notin seen
    /\ <<t, p>> \notin banned
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "offered"]]
    /\ due' = [due EXCEPT ![t] = [due[t] EXCEPT ![p] = now + ClaimWindow]]
    /\ UNCHANGED <<seen, banned, holder, now, late, paused, pauseBegan,
                   expiredWhilePaused>>

Claim(t, p) ==
    /\ phase[t][p] = "offered"
    /\ holder[t] = NoOne
    /\ now <= due[t][p]
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "claimed"]]
    /\ seen' = seen \cup {<<t, p>>}
    /\ holder' = [holder EXCEPT ![t] = p]
    /\ UNCHANGED <<banned, due, now, late, paused, pauseBegan,
                   expiredWhilePaused>>

Expire(t, p) ==
    /\ phase[t][p] = "offered"
    \* A paused event never loses a deadline (MSW-113).
    /\ ~paused
    /\ now >= due[t][p]
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "idle"]]
    /\ banned' = banned \cup {<<t, p>>}
    /\ expiredWhilePaused' =
        IF paused THEN expiredWhilePaused \cup {<<t, p>>}
        ELSE expiredWhilePaused
    /\ UNCHANGED <<seen, holder, due, now, late, paused, pauseBegan>>

SkipBefore(t, p) ==
    /\ phase[t][p] = "offered"
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "idle"]]
    /\ UNCHANGED <<seen, banned, holder, due, now, late, paused, pauseBegan,
                   expiredWhilePaused>>

Submit(t, p) ==
    /\ phase[t][p] = "claimed"
    /\ now <= due[t][p]
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder' = [holder EXCEPT ![t] = NoOne]
    /\ UNCHANGED <<seen, banned, due, now, late, paused, pauseBegan,
                   expiredWhilePaused>>

\* The deadline passed and the holder still has the track. The host decides.
PassDue(t, p) ==
    /\ phase[t][p] = "claimed"
    /\ now > due[t][p]
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "overdue"]]
    /\ UNCHANGED <<seen, banned, holder, due, now, late, paused, pauseBegan,
                   expiredWhilePaused>>

\* The host adds a file for the holder (MSW-201). It counts before or after
\* the deadline; a late add is recorded and the holder is released.
SubmitByHost(t, p) ==
    /\ phase[t][p] \in {"claimed", "overdue"}
    /\ late' = IF phase[t][p] = "overdue" THEN late \cup {<<t, p>>} ELSE late
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder' = [h \in Tracks |-> IF h = t THEN NoOne ELSE holder[h]]
    /\ UNCHANGED <<seen, banned, due, now, paused, pauseBegan, expiredWhilePaused>>

SkipAfter(t, p) ==
    /\ phase[t][p] = "claimed"
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder' = [holder EXCEPT ![t] = NoOne]
    /\ UNCHANGED <<seen, banned, due, now, late, paused, pauseBegan,
                   expiredWhilePaused>>

\* The host pauses the event. Every deadline waits (MSW-113).
Pause ==
    /\ ~paused
    /\ paused' = TRUE
    /\ pauseBegan' = now
    /\ UNCHANGED <<phase, seen, banned, holder, due, now, late,
                   expiredWhilePaused>>

\* The host resumes the event. Every open deadline moves by the pause length.
Resume ==
    LET shift == now - pauseBegan
    IN  /\ paused
        /\ paused' = FALSE
        /\ due' = [t \in Tracks |->
                      [p \in Participants |-> due[t][p] + shift]]
        /\ UNCHANGED <<phase, seen, banned, holder, now, late, pauseBegan,
                       expiredWhilePaused>>

Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<phase, seen, banned, holder, due, late, paused, pauseBegan,
                   expiredWhilePaused>>

Next ==
    \/ \E t \in Tracks, p \in Participants : Offer(t, p)
    \/ \E t \in Tracks, p \in Participants : Claim(t, p)
    \/ \E t \in Tracks, p \in Participants : Expire(t, p)
    \/ \E t \in Tracks, p \in Participants : SkipBefore(t, p)
    \/ \E t \in Tracks, p \in Participants : Submit(t, p)
    \/ \E t \in Tracks, p \in Participants : PassDue(t, p)
    \/ \E t \in Tracks, p \in Participants : SubmitByHost(t, p)
    \/ \E t \in Tracks, p \in Participants : SkipAfter(t, p)
    \/ Pause
    \/ Resume
    \/ Tick

Spec == Init /\ [][Next]_vars /\ WF_vars(Tick)

TypeOK ==
    /\ phase \in [Tracks -> [Participants -> {"idle", "offered", "claimed", "overdue", "done"}]]
    /\ seen \subseteq Tracks \X Participants
    /\ banned \subseteq Tracks \X Participants
    /\ holder \in [Tracks -> Participants \cup {NoOne}]
    /\ due \in [Tracks -> [Participants -> Nat]]
    /\ now \in Nat
    /\ late \subseteq Tracks \X Participants
    /\ paused \in BOOLEAN
    /\ pauseBegan \in Nat
    /\ pauseBegan <= now
    /\ expiredWhilePaused \subseteq Tracks \X Participants

NoRepeat ==
    \A t \in Tracks, p \in Participants :
        <<t, p>> \in seen => phase[t][p] \in {"claimed", "overdue", "done"}

NoOwnTrack ==
    \A t \in Tracks : holder[t] /= NoOne => holder[t] /= Owner[t]

\* Implied by AtMostOneActivePerPerson; kept for readers of the custody rule.
OneTrackPerPerson ==
    \A p \in Participants :
        Cardinality({t \in Tracks : holder[t] = p}) <= 1

NoExpiredReoffer ==
    \A t \in Tracks, p \in Participants :
        <<t, p>> \in banned => phase[t][p] /= "offered"

NoOwnOffer ==
    \A t \in Tracks, p \in Participants :
        phase[t][p] = "offered" => p /= Owner[t]

AtMostOneOfferPerTrack ==
    \A t \in Tracks :
        Cardinality({p \in Participants : phase[t][p] = "offered"}) <= 1

AtMostOneOfferPerPerson ==
    \A p \in Participants :
        Cardinality({t \in Tracks : phase[t][p] = "offered"}) <= 1

AtMostOneActivePerPerson ==
    \A p \in Participants :
        Cardinality({t \in Tracks : holder[t] = p \/ phase[t][p] = "offered"}) <= 1

\* A held or resolved turn was claimed first, so the pair is in the seen
\* ledger. This form is inductive: a claim adds the pair and no later action
\* removes it.
ActiveWasSeen ==
    \A t \in Tracks, p \in Participants :
        phase[t][p] \in {"claimed", "overdue", "done"} => <<t, p>> \in seen

\* A track is held only while the holder has an active turn.
HolderHasTurn ==
    \A t \in Tracks :
        holder[t] /= NoOne => phase[t][holder[t]] \in {"claimed", "overdue"}

\* The late mark names a resolved turn and never a live one.
LateWasDone ==
    \A t \in Tracks, p \in Participants :
        <<t, p>> \in late => phase[t][p] = "done"

\* A pause never loses a deadline (MSW-113).
NoExpiryWhilePaused ==
    expiredWhilePaused = {}

Inv ==
    /\ TypeOK
    /\ NoRepeat
    /\ NoOwnTrack
    /\ NoExpiredReoffer
    /\ NoOwnOffer
    /\ AtMostOneOfferPerTrack
    /\ AtMostOneOfferPerPerson
    /\ AtMostOneActivePerPerson
    /\ ActiveWasSeen
    /\ HolderHasTurn
    /\ LateWasDone
    /\ NoExpiryWhilePaused
=============================================================================
