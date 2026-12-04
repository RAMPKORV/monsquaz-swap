---------------------------- MODULE SwapClaimPR ----------------------------
EXTENDS Naturals, TLC
CONSTANTS Participants, Tracks, NoOne, ClaimWindow, MaxTime
VARIABLES phase, seen, banned, holder, due, now, late, paused, pauseBegan,
          expiredWhilePaused, autoSkipOn, skipped, late_expected
INSTANCE SwapClaim WITH AutoSkipGrace <- 1, Owner <- [t \in Tracks |-> IF t = "t1" THEN "p1" ELSE "p2"]
=============================================================================
