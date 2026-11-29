-------------------------- MODULE SwapAsyncPR ----------------------------
\* PR bound: 2 participants, 2 tracks, one claim per participant, and 3
\* logical ticks. The Init action chooses one re-offer policy, so one run
\* covers never, after-cooldown, and last-resort. The mutation bound in
\* SwapAsyncMutation is larger and exercises the third-person and claim-target
\* cases.
EXTENDS Naturals, TLC
CONSTANTS Participants, Tracks, NoTrack, ClaimWindow, Cooldown,
          ClaimsPerParticipant, MaxTime, Left, FillIns, PolicySet
VARIABLES offered, claimed, seen, expired, due, claim_at, pair_cool,
          cooldown, strikes, readiness, bad_ready_offer, bad_paused_wave,
          bad_last_resort, eventState, policy, now
INSTANCE SwapAsync WITH
    Owner <-
        [t \in Tracks |->
            CASE t = "t1" -> "p1"
              [] OTHER -> "p2"]
=============================================================================
