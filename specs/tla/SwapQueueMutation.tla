----------------------- MODULE SwapQueueMutation ------------------------
\* Mutation bound: 4 participants, 4 tracks, one left person, one fill-in,
\* two claims per participant, and 5 logical ticks. It is small enough for a
\* fast violation and large enough for a third claim, a repeated pair, and a
\* last-resort pair that another person can take.
EXTENDS Naturals, TLC
CONSTANTS Participants, Tracks, NoTrack, ClaimWindow,
          ClaimsPerParticipant, MaxTime, AutoSkipGrace, Left, FillIns
VARIABLES offered, claimed, seen, expired, due, claim_at, self_paused,
          readiness, bad_ready_offer, bad_paused_wave, bad_last_resort,
          eventState, now, autoSkip, decision, bad_silent_move,
          done, moved, bad_replace, pauseBegan, bad_expiry_paused,
          bad_decision_paused, bad_skip_grace, bad_auto_skip_paused
INSTANCE SwapQueue WITH
    Owner <-
        [t \in Tracks |->
            CASE t = "t1" -> "p1"
              [] t = "t2" -> "p2"
              [] t = "t3" -> "p3"
              [] OTHER -> "p4"]
=============================================================================
