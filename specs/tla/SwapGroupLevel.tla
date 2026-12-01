----------------------- MODULE SwapGroupLevel ------------------------
\* Design model for one level of a nested group shape (MSW-071).
\* Level 1 holds the matching rings. In each phase a person takes a track
\* only from the ring that the ring movement puts them in. The whole base
\* ring moves one ring forward per phase, so a deeper cell that lives inside
\* the ring stays together with the ring.
\* The model checks the hard invariants across the levels of the nesting:
\* no own track, one track per person in a phase, and no track twice for one
\* person across phases. A nested level that forgets an earlier phase repeats
\* a track for one person, and `NoRepeatAcrossLevels` catches it.
\* The model does not describe the pair level, SQLite, Discord, or files.
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Participants, Tracks, Owner, NoOne, RingCount, BaseRing, Phases

ASSUME Participants # {}
ASSUME Tracks # {}
ASSUME NoOne \notin Participants
ASSUME Owner \in [Tracks -> Participants]
ASSUME \A t1, t2 \in Tracks : Owner[t1] = Owner[t2] => t1 = t2
ASSUME RingCount \in Nat
ASSUME RingCount >= 2
ASSUME BaseRing \in [Participants -> 1 .. RingCount]
ASSUME \A g \in 1 .. RingCount : \E p \in Participants : BaseRing[p] = g
ASSUME \A g \in 1 .. RingCount :
    Cardinality({p \in Participants : BaseRing[p] = g}) =
    Cardinality({t \in Tracks : BaseRing[Owner[t]] = g})
ASSUME Phases \in Nat
ASSUME Phases >= 2

\* The ring that a person visits in a phase. Every member of a ring moves by
\* the same amount, so the ring and its cells stay together.
RingAt(ph, p) == ((BaseRing[p] - 1 + ph - 1) % RingCount) + 1

TrackRing(t) == BaseRing[Owner[t]]

VARIABLES plan, nextPhase

vars == <<plan, nextPhase>>

Init ==
    /\ plan = [ph \in 1 .. Phases |-> [t \in Tracks |-> NoOne]]
    /\ nextPhase = 1

Planned(ph) == \A t \in Tracks : plan[ph][t] /= NoOne

\* Add one phase. The matching is a bijection from tracks to participants.
\* The repeat guard looks at every earlier phase, and the ring guard reads the
\* nested level of the phase.
Assign(f) ==
    /\ nextPhase <= Phases
    /\ f \in [Tracks -> Participants]
    /\ \A p \in Participants : Cardinality({t \in Tracks : f[t] = p}) = 1
    /\ \A t \in Tracks : f[t] /= Owner[t]
    /\ \A r \in (1 .. (nextPhase - 1)), t \in Tracks : plan[r][t] /= f[t]
    /\ \A t \in Tracks : TrackRing(t) = RingAt(nextPhase, f[t])
    /\ plan' = [plan EXCEPT ![nextPhase] = f]
    /\ nextPhase' = nextPhase + 1

Next == \E f \in [Tracks -> Participants] : Assign(f)

Spec == Init /\ [][Next]_vars

CompleteRounds ==
    \A ph \in 1 .. Phases :
        Planned(ph) => \A p \in Participants :
            Cardinality({t \in Tracks : plan[ph][t] = p}) = 1

NoOwnTrack ==
    \A ph \in 1 .. Phases, t \in Tracks :
        plan[ph][t] /= NoOne => plan[ph][t] /= Owner[t]

\* A person never receives the same track twice, at any level of the nesting.
NoRepeatAcrossLevels ==
    \A t \in Tracks, p \in Participants :
        Cardinality({ph \in 1 .. Phases : plan[ph][t] = p}) <= 1

\* A person takes a track only from the ring of the phase.
NestedRing ==
    \A ph \in 1 .. Phases, t \in Tracks :
        plan[ph][t] /= NoOne => TrackRing(t) = RingAt(ph, plan[ph][t])

TypeOK ==
    /\ plan \in [1 .. Phases -> [Tracks -> Participants \cup {NoOne}]]
    /\ nextPhase \in 1 .. (Phases + 1)

Inv ==
    /\ TypeOK
    /\ CompleteRounds
    /\ NoOwnTrack
    /\ NoRepeatAcrossLevels
    /\ NestedRing
=============================================================================
