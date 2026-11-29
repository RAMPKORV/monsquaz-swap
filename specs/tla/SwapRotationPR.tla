---------------------------- MODULE SwapRotationPR ----------------------------
\* 4 participants x 4 tracks x 3 rounds with 2 groups. Each person owns one
\* track.
EXTENDS Naturals, FiniteSets, TLC
CONSTANTS Participants, Tracks, NoOne, Groups, Rounds, Rotation, PersonGroup0, PersonGroup1
VARIABLES round, assigned, seen, startSeen, personGroup, trackGroup
INSTANCE SwapRotation WITH Owner <- [t \in Tracks |-> CASE t = "t1" -> "p1" [] t = "t2" -> "p2" [] t = "t3" -> "p3" [] OTHER -> "p4"]
=============================================================================
