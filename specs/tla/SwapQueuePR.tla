-------------------------- MODULE SwapQueuePR ----------------------------
\* PR bound: 2 participants, 2 tracks, one claim per participant, and 3
\* logical ticks. The expiry rule is fixed (D-117, D-118). The mutation bound in
\* SwapQueueMutation is larger and exercises the third-person and claim-target
\* cases.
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
              [] OTHER -> "p2"]
=============================================================================
