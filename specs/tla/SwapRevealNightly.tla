-------------------------- MODULE SwapRevealNightly --------------------------
\* Nightly bound: 3 participants and 3 tracks.
EXTENDS Naturals, TLC
CONSTANTS Participants, Tracks, NoOne, OpenSchedule, QueueMode
VARIABLES eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
          confirmed, planComplete, queueDone, settled, worked, stopped, bad_finish,
          bad_stop, roundOpen, projection, presenter, artUploaded, artAtReveal, posts
INSTANCE SwapReveal WITH
    Owner <-
        [t \in Tracks |->
            CASE t = "t1" -> "p1"
              [] t = "t2" -> "p2"
              [] OTHER -> "p3"]
=============================================================================
