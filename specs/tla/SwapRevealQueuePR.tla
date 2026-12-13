---------------------------- MODULE SwapRevealQueuePR -----------------------------
\* Queue PR bound: 2 participants and 2 tracks, with D-124 queue gate.
EXTENDS Naturals, TLC
CONSTANTS Participants, Tracks, NoOne, OpenSchedule, QueueMode
VARIABLES eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
          confirmed, planComplete, queueDone, settled, worked, stopped, bad_finish,
          bad_stop, roundOpen, projection, presenter, artUploaded, artAtReveal, posts
INSTANCE SwapReveal WITH
    Owner <-
        [t \in Tracks |->
            CASE t = "t1" -> "p1"
              [] OTHER -> "p2"]
=============================================================================
