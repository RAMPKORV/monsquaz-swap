---------------------------- MODULE SwapRotationPR ----------------------------
EXTENDS Naturals, TLC
CONSTANTS Participants, Tracks, NoOne, Groups, Rounds, Rotation, PersonGroup0, PersonGroup1, TrackGroup0, TrackGroup1
VARIABLES round, assigned, seen, startSeen, personGroup, trackGroup
INSTANCE SwapRotation WITH Owner <- [t \in Tracks |-> IF t = "t1" THEN "p1" ELSE IF t = "t2" THEN "p2" ELSE IF t = "t3" THEN "p3" ELSE "p4"]
=============================================================================
