----------------------- MODULE SwapClaimFinish ------------------------
\* Finishability model for the classic claim and edit deadline (MSW-212).
\*
\* It extends the claim model with the edit deadline, a host extension, and a
\* host decision for a missed deadline. The property says that a claimed turn
\* is always resolvable, including after the host extends a missed deadline.
\* The mutation adds the defect: an extension suppresses the next decision,
\* so the turn stays claimed and the event never reaches the reveal.
\*
\* Out of scope: files, Discord, SQLite, the UI, re-offer settings. The model
\* treats a missed edit deadline as a host decision. A submission after the
\* deadline is out of scope, because the host resolves an overdue turn.
EXTENDS Naturals, Integers, FiniteSets, TLC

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
    EditWindow,
    \* @type: Int;
    MaxTime

ASSUME Participants # {}
ASSUME Tracks # {}
ASSUME NoOne \notin Participants
ASSUME Owner \in [Tracks -> Participants]
ASSUME ClaimWindow \in Nat
ASSUME EditWindow \in Nat
ASSUME MaxTime \in Nat

VARIABLES
    \* @type: Str -> (Str -> Str);
    phase,
    \* @type: Set(<<Str, Str>>);
    seen,
    \* @type: Str -> Str;
    holder,
    \* @type: Str -> (Str -> Int);
    due,
    \* @type: Str -> (Str -> Int);
    deadline,
    \* @type: Set(<<Str, Str>>);
    decisions,
    \* @type: Set(<<Str, Str>>);
    extended,
    \* @type: Bool;
    revealed,
    \* @type: Int;
    now

vars == <<phase, seen, holder, due, deadline, decisions, extended, revealed, now>>

Init ==
    /\ phase = [t \in Tracks |-> [p \in Participants |-> "idle"]]
    /\ seen = {}
    /\ holder = [t \in Tracks |-> NoOne]
    /\ due = [t \in Tracks |-> [p \in Participants |-> 0]]
    /\ deadline = [t \in Tracks |-> [p \in Participants |-> 0]]
    /\ decisions = {}
    /\ extended = {}
    /\ revealed = FALSE
    /\ now = 0

Offer(t, p) ==
    /\ phase[t][p] = "idle"
    /\ holder[t] = NoOne
    /\ p /= Owner[t]
    /\ \A other \in Participants : phase[t][other] /= "offered"
    /\ \A other \in Tracks : phase[other][p] /= "offered"
    /\ \A other \in Tracks : holder[other] /= p
    /\ <<t, p>> \notin seen
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "offered"]]
    /\ due' = [due EXCEPT ![t] = [due[t] EXCEPT ![p] = now + ClaimWindow]]
    /\ UNCHANGED <<seen, holder, deadline, decisions, extended, revealed, now>>

Claim(t, p) ==
    /\ phase[t][p] = "offered"
    /\ holder[t] = NoOne
    /\ now <= due[t][p]
    /\ now + EditWindow <= MaxTime
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "claimed"]]
    /\ seen' = seen \cup {<<t, p>>}
    /\ holder' = [holder EXCEPT ![t] = p]
    /\ deadline' = [deadline EXCEPT ![t] = [deadline[t] EXCEPT ![p] = now + EditWindow]]
    /\ UNCHANGED <<due, decisions, extended, revealed, now>>

Expire(t, p) ==
    /\ phase[t][p] = "offered"
    /\ now >= due[t][p]
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "idle"]]
    /\ UNCHANGED <<seen, holder, due, deadline, decisions, extended, revealed, now>>

SkipBefore(t, p) ==
    /\ phase[t][p] = "offered"
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "idle"]]
    /\ UNCHANGED <<seen, holder, due, deadline, decisions, extended, revealed, now>>

Submit(t, p) ==
    /\ phase[t][p] = "claimed"
    /\ now <= deadline[t][p]
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder' = [holder EXCEPT ![t] = NoOne]
    /\ UNCHANGED <<seen, due, deadline, decisions, extended, revealed, now>>

SkipAfter(t, p) ==
    /\ phase[t][p] = "claimed"
    /\ now <= deadline[t][p]
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder' = [holder EXCEPT ![t] = NoOne]
    /\ UNCHANGED <<seen, due, deadline, decisions, extended, revealed, now>>

\* A passed edit deadline opens a host decision. It opens every time the
\* deadline passes, including after an extension. A closed decision must
\* never mean a resolved turn.
DeadlinePassed(t, p) ==
    /\ phase[t][p] = "claimed"
    /\ now >= deadline[t][p]
    /\ <<t, p>> \notin decisions
    /\ decisions' = decisions \cup {<<t, p>>}
    /\ UNCHANGED <<phase, seen, holder, due, deadline, extended, revealed, now>>

\* The host extends a missed deadline. The decision closes, the deadline
\* moves, and the turn stays claimed. One extension per turn is enough to
\* exercise the defect.
HostExtend(t, p) ==
    /\ <<t, p>> \in decisions
    /\ <<t, p>> \notin extended
    /\ now + EditWindow <= MaxTime
    /\ deadline' = [deadline EXCEPT ![t] = [deadline[t] EXCEPT ![p] = now + EditWindow]]
    /\ decisions' = decisions \ {<<t, p>>}
    /\ extended' = extended \cup {<<t, p>>}
    /\ UNCHANGED <<phase, seen, holder, due, revealed, now>>

\* The host resolves the turn, by marking it missed or by passing the track.
HostResolve(t, p) ==
    /\ <<t, p>> \in decisions
    /\ phase' = [phase EXCEPT ![t] = [phase[t] EXCEPT ![p] = "done"]]
    /\ holder' = [holder EXCEPT ![t] = NoOne]
    /\ decisions' = decisions \ {<<t, p>>}
    /\ UNCHANGED <<seen, due, deadline, extended, revealed, now>>

\* The reveal needs every planned turn claimed at least once, every turn
\* settled, and no open decision.
Reveal ==
    /\ ~revealed
    /\ \A t \in Tracks : \E p \in Participants : <<t, p>> \in seen
    /\ \A t \in Tracks : holder[t] = NoOne
    /\ \A t \in Tracks, p \in Participants : phase[t][p] /= "offered"
    /\ decisions = {}
    /\ revealed' = TRUE
    /\ UNCHANGED <<phase, seen, holder, due, deadline, decisions, extended, now>>

Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<phase, seen, holder, due, deadline, decisions, extended, revealed>>

Next ==
    \/ \E t \in Tracks, p \in Participants : Offer(t, p)
    \/ \E t \in Tracks, p \in Participants : Claim(t, p)
    \/ \E t \in Tracks, p \in Participants : Expire(t, p)
    \/ \E t \in Tracks, p \in Participants : SkipBefore(t, p)
    \/ \E t \in Tracks, p \in Participants : Submit(t, p)
    \/ \E t \in Tracks, p \in Participants : SkipAfter(t, p)
    \/ \E t \in Tracks, p \in Participants : DeadlinePassed(t, p)
    \/ \E t \in Tracks, p \in Participants : HostExtend(t, p)
    \/ \E t \in Tracks, p \in Participants : HostResolve(t, p)
    \/ Reveal
    \/ Tick

\* The host and the clock move. A participant submission is voluntary; a
\* turn that the participant abandons must still settle through the host.
Spec == Init /\ [][Next]_vars
    /\ WF_vars(Tick)
    /\ WF_vars(Reveal)
    /\ \A t1 \in Tracks, p1 \in Participants : WF_vars(DeadlinePassed(t1, p1))
    /\ \A t2 \in Tracks, p2 \in Participants : WF_vars(HostExtend(t2, p2))
    /\ \A t3 \in Tracks, p3 \in Participants : WF_vars(HostResolve(t3, p3))

TypeOK ==
    /\ phase \in [Tracks -> [Participants -> {"idle", "offered", "claimed", "done"}]]
    /\ seen \subseteq Tracks \X Participants
    /\ holder \in [Tracks -> Participants \cup {NoOne}]
    /\ due \in [Tracks -> [Participants -> Nat]]
    /\ deadline \in [Tracks -> [Participants -> Nat]]
    /\ decisions \subseteq Tracks \X Participants
    /\ extended \subseteq Tracks \X Participants
    /\ revealed \in BOOLEAN
    /\ now \in Nat

NoRepeat ==
    \A t \in Tracks, p \in Participants :
        <<t, p>> \in seen => phase[t][p] \in {"claimed", "done"}

NoOwnTrack ==
    \A t \in Tracks : holder[t] /= NoOne => holder[t] /= Owner[t]

Settled ==
    /\ \A t \in Tracks : holder[t] = NoOne
    /\ \A t \in Tracks, p \in Participants : phase[t][p] /= "offered"
    /\ decisions = {}

\* From any reachable state, a claimed turn is resolved. The extension is
\* part of the path: after the moved deadline passes, a fresh decision opens.
TurnSettles ==
    \A t \in Tracks, p \in Participants :
        (phase[t][p] = "claimed") ~> (phase[t][p] = "done")

\* Once every planned turn was claimed and settled, the event reaches the
\* reveal.
RevealReachable ==
    ((\A t \in Tracks : \E p \in Participants : <<t, p>> \in seen) /\ Settled) ~> revealed

=============================================================================
