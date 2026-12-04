---------------------------- MODULE SwapClaim ----------------------------
\* Design model for the classic claim, offer, custody, and expiry rules.
\* It checks the core safety invariants for a small finite roster. It does
\* not model files, Discord, SQLite, the UI, or real time. It never offers an
\* expired pair again; the engine's last-resort re-offer (D-118) is modeled in
\* SwapQueue. It models the opt-in auto-skip after a host grace (D-117).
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
    MaxTime,
    \* The host-chosen auto-skip grace in ticks (D-117). 0 means off, the
    \* default: the host decides every missed turn.
    \* @type: Int;
    AutoSkipGrace

ASSUME Participants # {}
ASSUME Tracks # {}
ASSUME NoOne \notin Participants
ASSUME Owner \in [Tracks -> Participants]
ASSUME ClaimWindow \in Nat
ASSUME MaxTime \in Nat
ASSUME AutoSkipGrace \in Nat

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
    expiredWhilePaused,
    \* The host's auto-skip opt-in (D-117). Init explores both values.
    \* @type: Bool;
    autoSkipOn,
    \* Pairs that the auto-skip resolved. The set records a skip that ran
    \* while the opt-in was off.
    \* @type: Set(<<Str, Str>>);
    skipped,
    \* Pairs that arrived late. The model marks every one in `late`.
    \* @type: Set(<<Str, Str>>);
    late_expected,
    \* The auto-skip ran while the event was paused. The real system never
    \* adds it; the mutation does, and NoAutoSkipWhilePaused catches it.
    \* @type: Bool;
    bad_auto_skip_paused

vars == <<phase, seen, banned, holder, due, now, late, paused, pauseBegan,
          expiredWhilePaused, autoSkipOn, skipped, late_expected,
          bad_auto_skip_paused>>

\* D-126: every time judgement uses the pause start while the event is paused.
Clock == IF paused THEN pauseBegan ELSE now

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
    /\ autoSkipOn \in BOOLEAN
    /\ skipped = {}
    /\ late_expected = {}
    /\ bad_auto_skip_paused = FALSE

Offer(t, p) ==
    /\ ~paused
    /\ phase[t][p] = "idle"
    /\ holder[t] = NoOne
    /\ p /= Owner[t]
    /\ \A other \in Participants : phase[t][other] /= "offered"
    /\ \A other \in Tracks : phase[other][p] /= "offered"
    /\ \A other \in Tracks : holder[other] /= p
    /\ <<t, p>> \notin seen
    /\ <<t, p>> \notin banned
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "offered"]]
    /\ due' = [due EXCEPT ![t] = [due[t] EXCEPT ![p] = Clock + ClaimWindow]]
    /\ UNCHANGED <<seen, banned, holder, now, late, paused, pauseBegan,
                   expiredWhilePaused, autoSkipOn, skipped, late_expected, bad_auto_skip_paused>>

Claim(t, p) ==
    /\ phase[t][p] = "offered"
    /\ holder[t] = NoOne
    /\ Clock <= due[t][p]
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "claimed"]]
    /\ seen' = seen \cup {<<t, p>>}
    /\ holder' = [holder EXCEPT ![t] = p]
    /\ UNCHANGED <<banned, due, now, late, paused, pauseBegan,
                   expiredWhilePaused, autoSkipOn, skipped, late_expected, bad_auto_skip_paused>>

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
    /\ UNCHANGED <<seen, holder, due, now, late, paused, pauseBegan,
                   autoSkipOn, skipped, late_expected, bad_auto_skip_paused>>

SkipBefore(t, p) ==
    /\ phase[t][p] = "offered"
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "idle"]]
    /\ UNCHANGED <<seen, banned, holder, due, now, late, paused, pauseBegan,
                   expiredWhilePaused, autoSkipOn, skipped, late_expected, bad_auto_skip_paused>>

Submit(t, p) ==
    /\ phase[t][p] = "claimed"
    /\ Clock <= due[t][p]
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder' = [holder EXCEPT ![t] = NoOne]
    /\ UNCHANGED <<seen, banned, due, now, late, paused, pauseBegan,
                   expiredWhilePaused, autoSkipOn, skipped, late_expected, bad_auto_skip_paused>>

\* The deadline passed and the holder still has the track. The host decides.
PassDue(t, p) ==
    /\ phase[t][p] = "claimed"
    /\ Clock > due[t][p]
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "overdue"]]
    /\ UNCHANGED <<seen, banned, holder, due, now, late, paused, pauseBegan,
                   expiredWhilePaused, autoSkipOn, skipped, late_expected, bad_auto_skip_paused>>

\* The host adds a file for the holder (MSW-201). It counts before or after
\* the deadline; a late add is recorded and the holder is released.
SubmitByHost(t, p) ==
    /\ phase[t][p] \in {"claimed", "overdue"}
    /\ late' = IF phase[t][p] = "overdue" THEN late \cup {<<t, p>>} ELSE late
    /\ late_expected' =
        IF phase[t][p] = "overdue"
        THEN late_expected \cup {<<t, p>>}
        ELSE late_expected
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder' = [h \in Tracks |-> IF h = t THEN NoOne ELSE holder[h]]
    /\ UNCHANGED <<seen, banned, due, now, paused, pauseBegan, expiredWhilePaused, autoSkipOn, skipped, bad_auto_skip_paused>>

\* A participant file after the deadline (R1 M6, S12). The engine accepts it
\* while the claimed turn is past due and no host decision has closed it:
\* before the worker opens the overdue decision, and while that decision is
\* open. The turn ends and the late mark records it.
SubmitLate(t, p) ==
    /\ phase[t][p] \in {"claimed", "overdue"}
    /\ Clock > due[t][p]
    /\ late' = late \cup {<<t, p>>}
    /\ late_expected' = late_expected \cup {<<t, p>>}
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder' = [holder EXCEPT ![t] = NoOne]
    /\ UNCHANGED <<seen, banned, due, now, paused, pauseBegan,
                   expiredWhilePaused, autoSkipOn, skipped, bad_auto_skip_paused>>

\* The host closes the overdue decision as missed. The pair stays seen, the
\* holder is released, and a later file is refused: the turn is done.
HostMiss(t, p) ==
    /\ phase[t][p] = "overdue"
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder' = [holder EXCEPT ![t] = NoOne]
    /\ UNCHANGED <<seen, banned, due, now, late, paused, pauseBegan,
                   expiredWhilePaused, autoSkipOn, skipped, late_expected, bad_auto_skip_paused>>

SkipAfter(t, p) ==
    /\ phase[t][p] = "claimed"
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder' = [holder EXCEPT ![t] = NoOne]
    /\ UNCHANGED <<seen, banned, due, now, late, paused, pauseBegan,
                   expiredWhilePaused, autoSkipOn, skipped, late_expected, bad_auto_skip_paused>>

\* D-117: the one host-chosen exception to "no silent auto-advance". Only
\* when the host set a grace, the worker skips a missed claimed or overdue
\* turn that many ticks after its deadline. The pair stays seen, like a skip
\* after a claim. A paused event skips nothing: its clock waits. The history
\* flag records a skip that ran while the event was paused (D-126).
AutoSkip(t, p) ==
    /\ AutoSkipGrace > 0
    /\ autoSkipOn
    /\ ~paused
    /\ phase[t][p] \in {"claimed", "overdue"}
    /\ now >= due[t][p] + AutoSkipGrace
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder' = [holder EXCEPT ![t] = NoOne]
    /\ skipped' = skipped \cup {<<t, p>>}
    /\ bad_auto_skip_paused' = (bad_auto_skip_paused \/ paused)
    /\ UNCHANGED <<seen, banned, due, now, late, paused, pauseBegan,
                   expiredWhilePaused, autoSkipOn, late_expected>>

\* The host pauses the event. Every deadline waits (MSW-113).
Pause ==
    /\ ~paused
    /\ paused' = TRUE
    /\ pauseBegan' = now
    /\ UNCHANGED <<phase, seen, banned, holder, due, now, late,
                   expiredWhilePaused, autoSkipOn, skipped, late_expected, bad_auto_skip_paused>>

\* The host resumes the event. Every open deadline moves by the pause length.
Resume ==
    LET shift == now - pauseBegan
    IN  /\ paused
        /\ paused' = FALSE
        /\ due' = [t \in Tracks |->
                      [p \in Participants |-> due[t][p] + shift]]
        /\ UNCHANGED <<phase, seen, banned, holder, now, late, pauseBegan,
                       expiredWhilePaused, autoSkipOn, skipped, late_expected, bad_auto_skip_paused>>

Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<phase, seen, banned, holder, due, late, paused, pauseBegan,
                   expiredWhilePaused, autoSkipOn, skipped, late_expected, bad_auto_skip_paused>>

Next ==
    \/ \E t \in Tracks, p \in Participants : Offer(t, p)
    \/ \E t \in Tracks, p \in Participants : Claim(t, p)
    \/ \E t \in Tracks, p \in Participants : Expire(t, p)
    \/ \E t \in Tracks, p \in Participants : SkipBefore(t, p)
    \/ \E t \in Tracks, p \in Participants : Submit(t, p)
    \/ \E t \in Tracks, p \in Participants : PassDue(t, p)
    \/ \E t \in Tracks, p \in Participants : SubmitByHost(t, p)
    \/ \E t \in Tracks, p \in Participants : SubmitLate(t, p)
    \/ \E t \in Tracks, p \in Participants : HostMiss(t, p)
    \/ \E t \in Tracks, p \in Participants : SkipAfter(t, p)
    \/ \E t \in Tracks, p \in Participants : AutoSkip(t, p)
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
    /\ autoSkipOn \in BOOLEAN
    /\ skipped \subseteq Tracks \X Participants
    /\ late_expected \subseteq Tracks \X Participants
    /\ bad_auto_skip_paused \in BOOLEAN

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

\* D-117: only the host's opt-in lets the auto-skip resolve a turn.
NoAutoSkipWithoutOptIn ==
    autoSkipOn \/ skipped = {}

\* R1 M6/S12: every late file is marked in `late`, including a host add.
EveryLateFileMarked ==
    late_expected \subseteq late

\* D-126: a pause also freezes the auto-skip. The real system never skips a
\* turn while the event is paused.
NoAutoSkipWhilePaused ==
    ~bad_auto_skip_paused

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
    /\ NoAutoSkipWithoutOptIn
    /\ EveryLateFileMarked
    /\ NoAutoSkipWhilePaused
=============================================================================
