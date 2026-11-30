---------------------------- MODULE SwapHolePR -----------------------------
\* PR wrapper for classic holes (MSW-110, D-052). A hole is the planned cell
\* of a person who cannot take a turn now but did not leave: the person is
\* paused, has no seed, or is at the claim cap.
\*
\* Two people hold one track each in round 0. The model keeps one live planned
\* cell per round, and that cell belongs to p1, who is Unavailable. The round
\* opens and the cell becomes a hole with a skipped_before_claim record. p0 is
\* a tier-1 fill-in but owns the hole track, so only the card and the pass
\* paths exist here; the tier rules stay in SwapFillInPR.
\*
\* The hole state is reachable, so NoHoleSeen and the own-seeder mutation are
\* not vacuous: a mutation that makes the model fail proves that TLC reached a
\* hole.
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
        ELSE "p1" ]

Plan ==
    [ r \in Rounds |->
        [ t \in Tracks |->
            IF t = "t0" THEN "p1"
            ELSE "p0" ] ]

Tier1 == {}

HostList == <<"p0">>

\* The paused person in this roster. The engine also makes a hole for a person
\* without a seed and for a person at the claim cap; one reason is enough to
\* exercise the path.
Unavailable == {"p1"}

InitialSeen == {}

InitialFinished == {}

INSTANCE SwapFillIn WITH
    Owner <- Owner,
    Plan <- Plan,
    Tier1 <- Tier1,
    HostList <- HostList,
    InitialSeen <- InitialSeen,
    InitialFinished <- InitialFinished,
    Unavailable <- Unavailable
=============================================================================
