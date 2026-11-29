------------------------- MODULE SwapDeliveryMutation -------------------------
EXTENDS Naturals, TLC
CONSTANTS Effects, MaxAttempts, MaxCrashes
VARIABLES enqueued, pending, inflight, delivered, acked, failed, alerted,
          attempts, up, crashes
INSTANCE SwapDelivery WITH
    Keys <- {"k1", "k2", "k3"},
    Key <- [e \in Effects |->
        CASE e = "e1" -> "k1"
          [] e = "e2" -> "k1"
          [] OTHER -> "k3"]
=============================================================================
