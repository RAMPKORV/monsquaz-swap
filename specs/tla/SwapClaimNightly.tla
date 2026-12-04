---------------------------- MODULE SwapClaimNightly -----------------------
EXTENDS Naturals, TLC
CONSTANTS Participants, Tracks, NoOne, ClaimWindow, MaxTime
VARIABLES phase, seen, banned, holder, due, now, late, paused, pauseBegan,
          expiredWhilePaused, autoSkipOn, skipped, late_expected,
          bad_auto_skip_paused
INSTANCE SwapClaim WITH AutoSkipGrace <- 1, Owner <-
    [t \in Tracks |->
        CASE t = "t1" -> "p1"
          [] t = "t2" -> "p2"
          [] OTHER -> "p3"]
=============================================================================
