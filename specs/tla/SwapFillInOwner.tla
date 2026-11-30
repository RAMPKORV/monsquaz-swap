---------------------------- MODULE SwapFillInOwner -------------------------
\* Planned owner mutation wrapper. The plan gives p0 the track that p0 owns.
\* The base model refuses the planned offer, so the slot is a gap. The owner
\* mutation removes the guard and creates a planned offer to the owner.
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
        IF t = "t0" THEN "p0"
        ELSE NoOne ]

Plan ==
    [ r \in Rounds |->
        [ t \in Tracks |->
            IF t = "t0" THEN "p0"
            ELSE NoOne ] ]

Tier1 == {}

HostList == <<"p0">>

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
