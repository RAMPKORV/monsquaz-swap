------------------------ MODULE SwapClaimFinishPR ------------------------
\* Small finite instance for TLC. The model is SwapClaimFinish.
EXTENDS Naturals, TLC
CONSTANTS Participants, Tracks, NoOne, ClaimWindow, EditWindow, MaxTime, MaxRounds
VARIABLES phase, seen, holder, due, deadline, decisions, extended, revealed, round, now
INSTANCE SwapClaimFinish WITH Owner <-
    [t \in Tracks |-> IF t = "t1" THEN "p1" ELSE "p2"]
=============================================================================
