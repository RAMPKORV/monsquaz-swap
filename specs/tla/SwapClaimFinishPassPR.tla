------------------------ MODULE SwapClaimFinishPassPR ------------------------
\* Small finite instance for the pass-opens-round property (MSW-243). One
\* track keeps the state graph small: the property only needs a stranded slot,
\* the host pass, and the round it opens.
EXTENDS Naturals, TLC
CONSTANTS Participants, Tracks, NoOne, ClaimWindow, EditWindow, MaxTime, MaxRounds
VARIABLES phase, seen, holder, due, deadline, decisions, extended, revealed, round, now
INSTANCE SwapClaimFinish WITH Owner <-
    [t \in Tracks |-> "p1"]
=============================================================================
