---------------------------- MODULE SwapFillInLeave -------------------------
\* Leave and restore wrapper. The plan gives one person one track in each
\* round, so a leave in round 0 leaves a planned gap in round 1 and a restore
\* can start in a later round. It reuses the full fill-in model with a smaller
\* roster than the PR model.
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
        IF t = "t1" THEN "p1"
        ELSE NoOne ]

Plan ==
    [ r \in Rounds |->
        [ t \in Tracks |->
            IF t = "t0" THEN "p0"
            ELSE NoOne ] ]

Tier1 == {"p1"}

HostList == <<"p0", "p1">>

InitialSeen == {}

InitialFinished == {}

INSTANCE SwapFillIn WITH
    Owner <- Owner,
    Plan <- Plan,
    Tier1 <- Tier1,
    HostList <- HostList,
    InitialSeen <- InitialSeen,
    InitialFinished <- InitialFinished,
    Unavailable <- {}
=============================================================================
