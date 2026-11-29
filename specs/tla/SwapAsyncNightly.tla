------------------------ MODULE SwapAsyncNightly --------------------------
\* Nightly bound: 3 participants, 2 tracks, one left participant, one claim
\* per participant, and 6 logical ticks. The extra ticks reach the second
\* expiry, the automatic pause, the resume, and the cooldown-end re-offer.
\* One run covers all three re-offer policies.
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
