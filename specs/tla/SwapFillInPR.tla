---------------------------- MODULE SwapFillInPR ----------------------------
\* PR wrapper. Three participants and three tracks keep the TLC bound small
\* while every fill-in branch stays reachable.
\*
\* p2 carries the tier-1 role and owns t1. p1 already submitted a planned turn
\* on t0 before the model starts, so p1 is a tier-2 candidate. p0 holds the
\* live planned offer on t2. A skip or an expiry of that offer starts the
\* automatic chain from a stranded assignment.
\*
\* Round 0: p1 finished t0; p0 works t2; t1 is a gap.
\* Round 1: p0 works t0; t1 and t2 are gaps.
EXTENDS Naturals, TLC
CONSTANTS Participants, Tracks, Rounds, NoOne, RoundWindow,
          FillInClaimWindow, FillInEditWindow, HostDue, RestoreWindow,
          HandoffCap, AutoChainOffers, MaxTime
VARIABLES now, membership, round, opened, host_opened,
          planned, fill, chain,
          seen, regular_seen, extra_used, budget_used,
          resolved_tracks, decision, expired,
          restore_person, restore_status, restore_at, restore_answer_at,
          restored_round

Owner ==
    [ t \in Tracks |->
        IF t = "t1" THEN "p2"
        ELSE NoOne ]

Plan ==
    [ r \in Rounds |->
        [ t \in Tracks |->
            IF r = 0 /\ t = "t2" THEN "p0"
            ELSE IF r = 1 /\ t = "t0" THEN "p0"
            ELSE NoOne ] ]

Tier1 == {"p2"}

HostList == <<"p1", "p2", "p0">>

\* p1 submitted the planned turn on t0 in round 0 before the model scope.
InitialSeen == {<< "t0", "p1" >>}

InitialFinished == {<< 0, "p1" >>}

INSTANCE SwapFillIn WITH
    Owner <- Owner,
    Plan <- Plan,
    Tier1 <- Tier1,
    HostList <- HostList,
    InitialSeen <- InitialSeen,
    InitialFinished <- InitialFinished,
    Unavailable <- {}
=============================================================================
