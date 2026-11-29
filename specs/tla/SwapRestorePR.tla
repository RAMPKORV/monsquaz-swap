---------------------------- MODULE SwapRestorePR ----------------------------
\* scripts/formal/check.sh copies a mutated SwapRestore.tla next to this
\* module for the mutation runs.
EXTENDS SwapRestore

PROwner == [t \in Tracks |->
    CASE t = "t1" -> "p1"
      [] t = "t2" -> "p2"
      [] OTHER -> "p3"]
=============================================================================
