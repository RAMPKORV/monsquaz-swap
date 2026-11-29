---------------------------- MODULE SwapRotation ----------------------------
\* Design model for the classic group rotation modes (D-012, D-044, MSW-160).
\* It models the assignment constraint, not the randomized generator.
\* A round assigns each track to at most one participant, and each
\* participant to at most one track. A participant never receives their own
\* track and never receives the same track twice. A participant receives only
\* a track whose pool is in the group of the participant.
\*
\* Each round is one phase (cadence 1). At a phase end the rotation moves:
\* - participants: every person one group forward; pools stay.
\* - track_pools: every pool one group forward; people stay.
\* - merge_resplit: any new split that keeps the group sizes. Each track pool
\*   follows its owner, so a person always shares a group with their track.
\* Rotate both is not a value of Rotation (D-012).
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Participants, Tracks, Owner, NoOne, Groups, Rounds, Rotation,
          PersonGroup0, PersonGroup1

ASSUME Participants # {}
ASSUME Tracks # {}
ASSUME NoOne \notin Participants
ASSUME Owner \in [Tracks -> Participants]
ASSUME Groups = 2
ASSUME Rounds \in Nat
ASSUME Rotation \in {"participants", "track_pools", "merge_resplit"}
ASSUME PersonGroup0 \cap PersonGroup1 = {}
ASSUME PersonGroup0 \cup PersonGroup1 = Participants

VARIABLES round, assigned, seen, startSeen, personGroup, trackGroup

vars == <<round, assigned, seen, startSeen, personGroup, trackGroup>>

BaseGroup(p) == IF p \in PersonGroup0 THEN 0 ELSE 1

Init ==
    /\ round = 0
    /\ assigned = [t \in Tracks |-> NoOne]
    /\ seen = {}
    /\ startSeen = {}
    /\ personGroup = [p \in Participants |-> BaseGroup(p)]
    /\ trackGroup = [t \in Tracks |-> BaseGroup(Owner[t])]

GroupMatches(t, p) == personGroup[p] = trackGroup[t]

Assign(t, p) ==
    /\ round < Rounds
    /\ assigned[t] = NoOne
    /\ p /= Owner[t]
    /\ <<t, p>> \notin seen
    /\ \A other \in Tracks : assigned[other] /= p
    /\ GroupMatches(t, p)
    /\ assigned' = [assigned EXCEPT ![t] = p]
    /\ seen' = seen \cup {<<t, p>>}
    /\ UNCHANGED <<round, startSeen, personGroup, trackGroup>>

\* A split with the base group sizes.
Splits ==
    {g \in [Participants -> 0..(Groups - 1)] :
        Cardinality({p \in Participants : g[p] = 0}) = Cardinality(PersonGroup0)}

\* A phase ends when every track has a holder.
RoundComplete == \A t \in Tracks : assigned[t] /= NoOne

Rotate ==
    CASE Rotation = "participants" ->
            /\ personGroup' = [p \in Participants |-> (personGroup[p] + 1) % Groups]
            /\ trackGroup' = trackGroup
      [] Rotation = "track_pools" ->
            /\ personGroup' = personGroup
            /\ trackGroup' = [t \in Tracks |-> (trackGroup[t] + 1) % Groups]
      [] Rotation = "merge_resplit" ->
            \E g \in Splits :
                /\ personGroup' = g
                /\ trackGroup' = [t \in Tracks |-> g[Owner[t]]]

NextRound ==
    /\ round < Rounds
    /\ RoundComplete
    /\ round' = round + 1
    /\ assigned' = [t \in Tracks |-> NoOne]
    /\ Rotate
    /\ startSeen' = seen
    /\ UNCHANGED seen

Next ==
    \/ \E t \in Tracks, p \in Participants : Assign(t, p)
    \/ NextRound

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ round \in 0..Rounds
    /\ assigned \in [Tracks -> Participants \cup {NoOne}]
    /\ seen \subseteq Tracks \X Participants
    /\ startSeen \subseteq Tracks \X Participants
    /\ personGroup \in [Participants -> 0..(Groups - 1)]
    /\ trackGroup \in [Tracks -> 0..(Groups - 1)]

NoOwnTrack ==
    \A t \in Tracks : assigned[t] /= NoOne => assigned[t] /= Owner[t]

NoRepeat ==
    \A t \in Tracks, p \in Participants :
        <<t, p>> \in startSeen => assigned[t] /= p

AtMostOneTrackPerPerson ==
    \A p \in Participants :
        Cardinality({t \in Tracks : assigned[t] = p}) <= 1

GroupRule ==
    \A t \in Tracks : assigned[t] /= NoOne => GroupMatches(t, assigned[t])

\* A re-split keeps each person with their own track and keeps the group
\* sizes. The other two modes move one side only, so the sizes hold too.
ResplitKeepsUnits ==
    Rotation = "merge_resplit" =>
        /\ \A t \in Tracks : trackGroup[t] = personGroup[Owner[t]]
        /\ personGroup \in Splits

=============================================================================
