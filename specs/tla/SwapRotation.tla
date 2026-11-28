---------------------------- MODULE SwapRotation ----------------------------
\* Design model for the classic plan shape and rotation modes (MSW-090).
\* It models the assignment constraint, not the randomized generator.
\* Rounds are finite. A round assigns each track to at most one participant,
\* and each participant to at most one track. A participant never receives
\* their own track and never receives the same track twice. When the rotation
\* is participants or track pools, the group of the track must match the group
\* of the participant. Merge and re-split has no fixed group relation.
\*
\* Multi-round progress is modeled with a bounded round counter. The model
\* covers the invariants that the Rust planner and the host preview must keep.
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Participants, Tracks, Owner, NoOne, Groups, Rounds, Rotation, PersonGroup0, PersonGroup1, TrackGroup0, TrackGroup1

ASSUME Participants # {}
ASSUME Tracks # {}
ASSUME NoOne \notin Participants
ASSUME Owner \in [Tracks -> Participants]
ASSUME Groups = 2
ASSUME Rounds \in Nat
ASSUME Rotation \in {"participants", "track_pools", "merge_resplit"}
ASSUME PersonGroup0 \subseteq Participants
ASSUME PersonGroup1 \subseteq Participants
ASSUME PersonGroup0 \cap PersonGroup1 = {}
ASSUME PersonGroup0 \cup PersonGroup1 = Participants
ASSUME TrackGroup0 \subseteq Tracks
ASSUME TrackGroup1 \subseteq Tracks
ASSUME TrackGroup0 \cap TrackGroup1 = {}
ASSUME TrackGroup0 \cup TrackGroup1 = Tracks
ASSUME \A t \in TrackGroup0 : Owner[t] \in PersonGroup0
ASSUME \A t \in TrackGroup1 : Owner[t] \in PersonGroup1

VARIABLES round, assigned, seen, startSeen, personGroup, trackGroup

vars == <<round, assigned, seen, startSeen, personGroup, trackGroup>>

Init ==
    /\ round = 0
    /\ assigned = [t \in Tracks |-> NoOne]
    /\ seen = {}
    /\ startSeen = {}
    /\ personGroup = [p \in Participants |-> IF p \in PersonGroup0 THEN 0 ELSE 1]
    /\ trackGroup = [t \in Tracks |-> IF t \in TrackGroup0 THEN 0 ELSE 1]

\* The group rule for the current rotation.
GroupMatches(t, p) ==
    CASE Rotation = "merge_resplit" -> TRUE
      [] OTHER -> personGroup[p] = trackGroup[t]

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

\* A round ends when every track has a holder.
RoundComplete ==
    \A t \in Tracks : assigned[t] /= NoOne

NextRound ==
    /\ round < Rounds
    /\ RoundComplete
    /\ round' = round + 1
    /\ assigned' = [t \in Tracks |-> NoOne]
    /\ personGroup' =
        IF Rotation = "participants"
        THEN [p \in Participants |-> (personGroup[p] + 1) % Groups]
        ELSE personGroup
    /\ trackGroup' =
        IF Rotation = "track_pools"
        THEN [t \in Tracks |-> (trackGroup[t] + 1) % Groups]
        ELSE trackGroup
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

AtMostOnePersonPerTrack ==
    \A t \in Tracks :
        Cardinality({p \in Participants : assigned[t] = p}) <= 1

GroupRule ==
    \A t \in Tracks, p \in Participants :
        assigned[t] = p => GroupMatches(t, p)

=============================================================================
