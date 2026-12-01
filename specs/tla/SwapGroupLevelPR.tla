---------------------- MODULE SwapGroupLevelPR ----------------------
\* PR bound: 6 participants, 6 tracks, 2 rings of 3, 3 phases.
\* A ring of 3 has two derangements, so three phases can avoid a repeat.
EXTENDS Naturals, TLC
CONSTANTS Participants, Tracks, NoOne, RingCount, Phases
VARIABLES plan, nextPhase
INSTANCE SwapGroupLevel WITH
    Owner <-
        [t \in Tracks |->
            CASE t = "t1" -> "p1"
              [] t = "t2" -> "p2"
              [] t = "t3" -> "p3"
              [] t = "t4" -> "p4"
              [] t = "t5" -> "p5"
              [] OTHER -> "p6"],
    BaseRing <-
        [p \in Participants |->
            IF p \in {"p1", "p2", "p3"} THEN 1 ELSE 2]
=============================================================================
