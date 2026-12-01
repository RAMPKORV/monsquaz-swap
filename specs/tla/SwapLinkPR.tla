---------------------------- MODULE SwapLinkPR ------------------------------
\* PR wrapper for the host remove and the alt-account link (D-058, MSW-116).
\*
\* Three accounts and three tracks, and each of the first two accounts owns one
\* track. The third account seeds the track that is free for the link:
\*
\*   Owner[t0] = c   the free track
\*   Owner[t1] = a   a's seed
\*   Owner[t2] = b   b's seed
\*
\* a claims t0, so the seen union has a witness after Link(a, b). The own-track
\* union has a witness as soon as the link exists, because b seeded t2.
EXTENDS Naturals, FiniteSets

CONSTANTS Accounts, Tracks

VARIABLES linked, seen, touched, active, held, removed, blocked

Owner ==
    [ t \in Tracks |->
        CASE t = "t0" -> "c"
          [] t = "t1" -> "a"
          [] OTHER -> "b" ]

INSTANCE SwapLink WITH
    Owner <- Owner

=============================================================================
