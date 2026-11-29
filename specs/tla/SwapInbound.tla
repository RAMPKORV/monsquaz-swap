----------------------------- MODULE SwapInbound -----------------------------
(***************************************************************************)
(* Inbound DM recovery for one participant and one edit deadline.          *)
(*                                                                         *)
(* A participant sends files 1..N to the bot in order. The gateway gives a *)
(* live event only while the bot is online. Discord does not replay a gap. *)
(* The backfill reads the DM channel after the cursor, one message at a    *)
(* time. A disconnect or a restart holds live events and the deadline tick *)
(* until the backfill after the next ready session ends. A restart first   *)
(* moves a deadline that fell inside the outage, then runs the backfill,   *)
(* and only then lets the deadline tick expire. The app judges lateness by *)
(* the send time of the message.                                           *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS N, MaxTime, Due0, MaxCrashes, MaxDisconnects

NotSent == MaxTime + 1
Msgs == 1 .. N

VARIABLES
    now,          \* clock, UTC seconds abstracted to ticks
    up,           \* the app runs
    online,       \* the gateway session is ready
    gapPending,   \* live events wait for the backfill
    shiftPending, \* a restart has not moved the outage deadlines yet
    sentAt,       \* send time of each message, NotSent before the send
    offlineSent,  \* messages sent while the gateway was not online
    live,         \* in-memory live queue, FIFO
    cursor,       \* last message that the cursor passed
    inflight,     \* message that the backfill fetched and did not process
    processed,    \* number of times the app processed each message
    verdict,      \* "none", "accepted", or "late"
    submitted,    \* the app accepted a file for the assignment
    due,          \* the current edit deadline
    expired,      \* the deadline tick expired the assignment
    lastOnline,   \* the last recorded run time
    outages,      \* recorded outages as <<from, to>>
    crashes,
    disconnects

vars == << now, up, online, gapPending, shiftPending, sentAt, offlineSent,
           live, cursor, inflight, processed, verdict, submitted, due,
           expired, lastOnline, outages, crashes, disconnects >>

LastSent == Cardinality({m \in Msgs : sentAt[m] /= NotSent})

TypeOK ==
    /\ now \in 0 .. MaxTime
    /\ up \in BOOLEAN /\ online \in BOOLEAN
    /\ gapPending \in BOOLEAN /\ shiftPending \in BOOLEAN
    /\ sentAt \in [Msgs -> 0 .. NotSent]
    /\ offlineSent \subseteq Msgs
    /\ live \in Seq(Msgs)
    /\ cursor \in 0 .. N
    /\ inflight \in 0 .. N
    /\ processed \in [Msgs -> 0 .. 2]
    /\ verdict \in [Msgs -> {"none", "accepted", "late"}]
    /\ submitted \in BOOLEAN /\ expired \in BOOLEAN
    /\ due \in Nat
    /\ lastOnline \in 0 .. MaxTime
    /\ crashes \in 0 .. MaxCrashes /\ disconnects \in 0 .. MaxDisconnects

Init ==
    /\ now = 0
    /\ up = TRUE /\ online = TRUE
    /\ gapPending = FALSE /\ shiftPending = FALSE
    /\ sentAt = [m \in Msgs |-> NotSent]
    /\ offlineSent = {}
    /\ live = << >>
    /\ cursor = 0 /\ inflight = 0
    /\ processed = [m \in Msgs |-> 0]
    /\ verdict = [m \in Msgs |-> "none"]
    /\ submitted = FALSE /\ expired = FALSE
    /\ due = Due0
    /\ lastOnline = 0
    /\ outages = {}
    /\ crashes = 0 /\ disconnects = 0

(* Process one message. The processed-attachment mark makes a second read *)
(* a no-op. A late file is terminal: it counts as processed.              *)
Process(m) ==
    IF processed[m] = 0
    THEN /\ processed' = [processed EXCEPT ![m] = @ + 1]
         /\ verdict' = [verdict EXCEPT ![m] =
                IF sentAt[m] > due THEN "late" ELSE "accepted"]
         /\ submitted' = (submitted \/ sentAt[m] <= due)
    ELSE UNCHANGED << processed, verdict, submitted >>

\* The app records its run time at each tick (the dispatcher heartbeat).
Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ lastOnline' = IF up THEN now + 1 ELSE lastOnline
    /\ UNCHANGED << up, online, gapPending, shiftPending, sentAt, offlineSent,
                    live, cursor, inflight, processed, verdict, submitted,
                    due, expired, outages, crashes, disconnects >>

\* The participant sends the next file. Only an online gateway sees it.
Send ==
    /\ LastSent < N
    /\ LET m == LastSent + 1 IN
       /\ sentAt' = [sentAt EXCEPT ![m] = now]
       /\ live' = IF online THEN Append(live, m) ELSE live
       /\ offlineSent' = IF online THEN offlineSent ELSE offlineSent \cup {m}
    /\ UNCHANGED << now, up, online, gapPending, shiftPending, cursor,
                    inflight, processed, verdict, submitted, due, expired,
                    lastOnline, outages, crashes, disconnects >>

\* The per-participant queue handles the oldest live event.
LiveEvent ==
    /\ up
    /\ live /= << >>
    /\ ~gapPending
    /\ LET m == Head(live) IN
       /\ Process(m)
       /\ cursor' = IF m > cursor THEN m ELSE cursor
    /\ live' = Tail(live)
    /\ UNCHANGED << now, up, online, gapPending, shiftPending, sentAt,
                    offlineSent, inflight, due, expired, lastOnline, outages,
                    crashes, disconnects >>

BackfillFetch ==
    /\ up /\ online /\ gapPending /\ ~shiftPending
    /\ inflight = 0
    /\ cursor < LastSent
    /\ inflight' = cursor + 1
    /\ cursor' = cursor
    /\ UNCHANGED << now, up, online, gapPending, shiftPending, sentAt,
                    offlineSent, live, processed, verdict, submitted, due,
                    expired, lastOnline, outages, crashes, disconnects >>

BackfillProcess ==
    /\ up /\ online
    /\ inflight /= 0
    /\ Process(inflight)
    /\ cursor' = inflight
    /\ inflight' = 0
    /\ UNCHANGED << now, up, online, gapPending, shiftPending, sentAt,
                    offlineSent, live, due, expired, lastOnline, outages,
                    crashes, disconnects >>

BackfillDone ==
    /\ up /\ online /\ gapPending /\ ~shiftPending
    /\ inflight = 0
    /\ cursor = LastSent
    /\ gapPending' = FALSE
    /\ UNCHANGED << now, up, online, shiftPending, sentAt, offlineSent, live,
                    cursor, inflight, processed, verdict, submitted, due,
                    expired, lastOnline, outages, crashes, disconnects >>

Backfill == BackfillFetch \/ BackfillProcess \/ BackfillDone

\* The gateway closes. The app keeps running and holds the deadline tick.
Disconnect ==
    /\ up /\ online
    /\ disconnects < MaxDisconnects
    /\ online' = FALSE
    /\ gapPending' = TRUE
    /\ disconnects' = disconnects + 1
    /\ UNCHANGED << now, up, shiftPending, sentAt, offlineSent,
                    live, cursor, inflight, processed, verdict, submitted,
                    due, expired, lastOnline, outages, crashes >>

\* A new session is ready. Discord does not replay the gap.
Reconnect ==
    /\ up /\ ~online
    /\ online' = TRUE
    /\ gapPending' = TRUE
    /\ UNCHANGED << now, up, shiftPending, sentAt, offlineSent, live, cursor,
                    inflight, processed, verdict, submitted, due, expired,
                    lastOnline, outages, crashes, disconnects >>

\* The app stops. The in-memory queue and the fetched message are lost.
Crash ==
    /\ up
    /\ crashes < MaxCrashes
    /\ up' = FALSE /\ online' = FALSE
    /\ live' = << >>
    /\ inflight' = 0
    /\ crashes' = crashes + 1
    /\ UNCHANGED << now, gapPending, shiftPending, sentAt, offlineSent, cursor,
                    processed, verdict, submitted, due, expired, lastOnline,
                    outages, disconnects >>

Restart ==
    /\ ~up
    /\ up' = TRUE /\ online' = TRUE
    /\ gapPending' = TRUE
    /\ shiftPending' = TRUE
    /\ UNCHANGED << now, sentAt, offlineSent, live, cursor, inflight,
                    processed, verdict, submitted, due, expired, lastOnline,
                    outages, crashes, disconnects >>

\* A deadline inside the outage moves forward by the outage length.
OutageShift ==
    /\ up /\ shiftPending
    /\ LET from == lastOnline
           to == now
       IN /\ due' = IF ~expired /\ ~submitted /\ from < due /\ due <= to
                    THEN due + (to - from) ELSE due
          /\ outages' = outages \cup {<< from, to >>}
          /\ lastOnline' = now
    /\ shiftPending' = FALSE
    /\ UNCHANGED << now, up, online, gapPending, sentAt, offlineSent, live,
                    cursor, inflight, processed, verdict, submitted, expired,
                    crashes, disconnects >>

\* The deadline tick. Expiry stands for the penalty: an offer strike or an
\* overdue decision. It never advances a round.
Expire ==
    /\ up /\ ~shiftPending
    /\ ~gapPending \* expiry waits for the backfill
    /\ now > due
    /\ ~submitted /\ ~expired
    /\ expired' = TRUE
    /\ UNCHANGED << now, up, online, gapPending, shiftPending, sentAt,
                    offlineSent, live, cursor, inflight, processed, verdict,
                    submitted, due, lastOnline, outages, crashes, disconnects >>

Next ==
    \/ Tick \/ Send \/ LiveEvent \/ Backfill
    \/ Disconnect \/ Reconnect \/ Crash \/ Restart
    \/ OutageShift \/ Expire

Spec ==
    /\ Init /\ [][Next]_vars
    /\ WF_vars(LiveEvent)
    /\ WF_vars(Backfill)
    /\ WF_vars(Reconnect)
    /\ WF_vars(Restart)
    /\ WF_vars(OutageShift)

(* Safety *)

ExactlyOnce == \A m \in Msgs : processed[m] <= 1

\* A message sent before the deadline is never rejected as late.
OnTimeAccepted == \A m \in Msgs : verdict[m] = "late" => sentAt[m] > due

\* Every message at or before the cursor is processed, or the backfill holds it.
CursorSafe == \A m \in 1 .. cursor : processed[m] = 1 \/ m = inflight

\* No expiry at a deadline inside an outage, and no expiry while an on-time
\* file from a gap waits for the backfill.
NoPenaltyForOutage ==
    expired =>
        /\ \A o \in outages : ~(o[1] < due /\ due <= o[2])
        /\ \A m \in offlineSent : sentAt[m] > due

(* Liveness *)

NoLostMessage == \A m \in Msgs : (sentAt[m] /= NotSent) ~> (processed[m] = 1)
=============================================================================
