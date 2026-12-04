----------------------------- MODULE SwapInbound -----------------------------
(***************************************************************************)
(* Inbound DM recovery for one participant and one edit deadline.          *)
(*                                                                         *)
(* A participant sends files 1..N to the bot in order. The gateway gives a *)
(* live event only while the bot is online. Discord does not replay a gap. *)
(* The backfill reads the DM channel after the cursor, one message at a    *)
(* time. A disconnect or a restart holds live events and the deadline tick *)
(* until the backfill after the next ready session ends. A restart first   *)
(* holds a deadline that fell inside the outage (D-054), then runs the     *)
(* backfill, and only then lets the deadline tick expire. A held deadline  *)
(* waits for the host; only the host moves a deadline. The app judges      *)
(* lateness by the send time of the message. A late file still counts      *)
(* while the deadline is held or the overdue decision is open.             *)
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
    holdPending,  \* a restart has not recorded the outage hold yet
    sentAt,       \* send time of each message, NotSent before the send
    offlineSent,  \* messages sent while the gateway was not online
    live,         \* in-memory live queue, FIFO
    cursor,       \* last message that the cursor passed
    inflight,     \* message that the backfill fetched and did not process
    processed,    \* number of times the app processed each message
    verdict, verdictDue,      \* "none", "accepted", or "late"
    submitted,    \* the app accepted a file for the assignment
    due,          \* the current edit deadline
    expired,      \* the deadline tick expired the assignment
    lastOnline,   \* the last recorded run time
    downFrom,     \* the moment the gateway left Online, 0 while online
    windows,      \* every gateway window as <<from, to, era>> (era = granted)
    outages,      \* recorded outages as <<from, to>>
    holds,        \* outages whose welcome-back card waits for the host
    granted,      \* total extension that the host granted
    crashes,
    disconnects

vars == << now, up, online, gapPending, holdPending, sentAt, offlineSent,
           live, cursor, inflight, processed, verdict, verdictDue, submitted, due,
           expired, lastOnline, downFrom, windows, outages, holds, granted,
           crashes, disconnects >>

\* A welcome-back card holds the current deadline.
Held == \E h \in holds : h[1] < due /\ due <= h[2]

LastSent == Cardinality({m \in Msgs : sentAt[m] /= NotSent})

TypeOK ==
    /\ now \in 0 .. MaxTime
    /\ up \in BOOLEAN /\ online \in BOOLEAN
    /\ gapPending \in BOOLEAN /\ holdPending \in BOOLEAN
    /\ sentAt \in [Msgs -> 0 .. NotSent]
    /\ offlineSent \subseteq Msgs
    /\ live \in Seq(Msgs)
    /\ cursor \in 0 .. N
    /\ inflight \in 0 .. N
    /\ processed \in [Msgs -> 0 .. 2]
    /\ verdict \in [Msgs -> {"none", "accepted", "late"}]
    /\ verdictDue \in [Msgs -> Nat]
    /\ submitted \in BOOLEAN /\ expired \in BOOLEAN
    /\ due \in Nat
    /\ lastOnline \in 0 .. MaxTime
    /\ downFrom \in 0 .. MaxTime
    /\ windows \subseteq ((0 .. MaxTime) \X (0 .. MaxTime) \X Nat)
    /\ holds \subseteq outages
    /\ granted \in Nat
    /\ crashes \in 0 .. MaxCrashes /\ disconnects \in 0 .. MaxDisconnects

Init ==
    /\ now = 0
    /\ up = TRUE /\ online = TRUE
    /\ gapPending = FALSE /\ holdPending = FALSE
    /\ sentAt = [m \in Msgs |-> NotSent]
    /\ verdictDue = [m \in Msgs |-> Due0]
    /\ offlineSent = {}
    /\ live = << >>
    /\ cursor = 0 /\ inflight = 0
    /\ processed = [m \in Msgs |-> 0]
    /\ verdict = [m \in Msgs |-> "none"]
    /\ submitted = FALSE /\ expired = FALSE
    /\ due = Due0
    /\ lastOnline = 0
    /\ downFrom = 0
    /\ windows = {} /\ outages = {} /\ holds = {} /\ granted = 0
    /\ crashes = 0 /\ disconnects = 0

(* Process one message. The processed-attachment mark makes a second read *)
(* a no-op. A late file is terminal: it counts as processed. A deadline   *)
(* is soft: a file after it still counts while the deadline is held or    *)
(* the overdue decision (Expire) is open.                                  *)
Process(m) ==
    IF processed[m] = 0
    THEN /\ processed' = [processed EXCEPT ![m] = @ + 1]
         /\ verdict' = [verdict EXCEPT ![m] =
                IF sentAt[m] > due /\ ~Held /\ ~expired THEN "late" ELSE "accepted"]
         /\ verdictDue' = [verdictDue EXCEPT ![m] = due]
         /\ submitted' = (submitted \/ ~(sentAt[m] > due /\ ~Held /\ ~expired))
    ELSE UNCHANGED << processed, verdict, verdictDue, submitted >>

\* The app records its run time at each tick (the dispatcher heartbeat).
Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    \* MSW-270: a run while the gateway is down must not move the time.
    /\ lastOnline' = IF up /\ online THEN now + 1 ELSE lastOnline
    /\ UNCHANGED << up, online, gapPending, holdPending, sentAt, offlineSent,
                    live, cursor, inflight, processed, verdict, verdictDue, submitted,
                    due, expired, downFrom, windows, outages, holds, granted,
                    crashes, disconnects >>

\* The participant sends the next file. Only an online gateway sees it.
Send ==
    /\ LastSent < N
    /\ LET m == LastSent + 1 IN
       /\ sentAt' = [sentAt EXCEPT ![m] = now]
       /\ live' = IF online THEN Append(live, m) ELSE live
       /\ offlineSent' = IF online THEN offlineSent ELSE offlineSent \cup {m}
    /\ UNCHANGED << now, up, online, gapPending, holdPending, cursor,
                    inflight, processed, verdict, verdictDue, submitted, due, expired,
                    lastOnline, downFrom, windows, outages, holds, granted,
                    crashes, disconnects >>

\* The per-participant queue handles the oldest live event.
LiveEvent ==
    /\ up
    /\ live /= << >>
    /\ ~gapPending
    /\ LET m == Head(live) IN
       /\ Process(m)
       /\ cursor' = IF m > cursor THEN m ELSE cursor
    /\ live' = Tail(live)
    /\ UNCHANGED << now, up, online, gapPending, holdPending, sentAt,
                    offlineSent, inflight, due, expired, lastOnline, downFrom,
                    windows, outages, holds, granted, crashes, disconnects >>

BackfillFetch ==
    /\ up /\ online /\ gapPending /\ ~holdPending
    /\ inflight = 0
    /\ cursor < LastSent
    /\ inflight' = cursor + 1
    /\ cursor' = cursor
    /\ UNCHANGED << now, up, online, gapPending, holdPending, sentAt,
                    offlineSent, live, processed, verdict, verdictDue, submitted, due,
                    expired, lastOnline, downFrom, windows, outages, holds,
                    granted, crashes, disconnects >>

BackfillProcess ==
    /\ up /\ online
    /\ inflight /= 0
    /\ Process(inflight)
    /\ cursor' = inflight
    /\ inflight' = 0
    /\ UNCHANGED << now, up, online, gapPending, holdPending, sentAt,
                    offlineSent, live, due, expired, lastOnline, downFrom,
                    windows, outages, holds, granted, crashes, disconnects >>

BackfillDone ==
    /\ up /\ online /\ gapPending /\ ~holdPending
    /\ inflight = 0
    /\ cursor = LastSent
    /\ gapPending' = FALSE
    /\ UNCHANGED << now, up, online, holdPending, sentAt, offlineSent, live,
                    cursor, inflight, processed, verdict, verdictDue, submitted, due,
                    expired, lastOnline, downFrom, windows, outages, holds,
                    granted, crashes, disconnects >>

Backfill == BackfillFetch \/ BackfillProcess \/ BackfillDone

\* The gateway closes. The app keeps running and holds the deadline tick.
Disconnect ==
    /\ up /\ online
    /\ disconnects < MaxDisconnects
    /\ online' = FALSE
    /\ gapPending' = TRUE
    /\ downFrom' = now
    /\ disconnects' = disconnects + 1
    /\ UNCHANGED << now, up, holdPending, sentAt, offlineSent,
                    live, cursor, inflight, processed, verdict, verdictDue, submitted,
                    due, expired, lastOnline, windows, outages, holds, granted, crashes >>

\* A new session is ready. Discord does not replay the gap.
Reconnect ==
    /\ up /\ ~online
    /\ online' = TRUE
    /\ gapPending' = TRUE
    \* MSW-270: a gateway window is an outage. The window is recorded and a
    \* deadline inside it is held, exactly as a restart does.
    /\ LET w == << downFrom, now >> IN
       /\ windows' = windows \cup {<< w[1], w[2], granted >>}
       /\ outages' = outages \cup {w}
       /\ holds' = IF ~expired /\ ~submitted /\ w[1] < due /\ due <= w[2]
                   THEN holds \cup {w} ELSE holds
    /\ downFrom' = 0
    /\ UNCHANGED << now, up, holdPending, sentAt, offlineSent, live, cursor,
                    inflight, processed, verdict, verdictDue, submitted, due, expired,
                    lastOnline, granted, crashes, disconnects >>

\* The app stops. The in-memory queue and the fetched message are lost.
Crash ==
    /\ up
    /\ crashes < MaxCrashes
    /\ up' = FALSE /\ online' = FALSE
    /\ live' = << >>
    /\ inflight' = 0
    /\ downFrom' = IF online THEN now ELSE downFrom
    /\ crashes' = crashes + 1
    /\ UNCHANGED << now, gapPending, holdPending, sentAt, offlineSent, cursor,
                    processed, verdict, verdictDue, submitted, due, expired, lastOnline,
                    windows, outages, holds, granted, disconnects >>

Restart ==
    /\ ~up
    /\ up' = TRUE /\ online' = TRUE
    /\ gapPending' = TRUE
    /\ holdPending' = TRUE
    /\ UNCHANGED << now, sentAt, offlineSent, live, cursor, inflight,
                    processed, verdict, verdictDue, submitted, due, expired, lastOnline,
                    downFrom, windows, outages, holds, granted, crashes, disconnects >>

\* A deadline inside the outage is held. The deadline does not move.
OutageHold ==
    /\ up /\ holdPending
    /\ LET from == lastOnline
           to == now
       IN /\ due' = due \* only a host action moves a deadline
          /\ LET held == ~expired /\ ~submitted /\ from < due /\ due <= to IN
             /\ holds' = IF held THEN holds \cup {<< from, to >>} ELSE holds
             /\ outages' = outages \cup {<< from, to >>}
             \* Only a window that actually holds the deadline can excuse a
             \* later expiry. A window recorded after the expiry (or for a
             \* submitted turn) must not make NoPenaltyForOutage fail in
             \* hindsight.
             /\ windows' = IF held THEN windows \cup {<< from, to, granted >>}
                             ELSE windows
          /\ lastOnline' = now
    /\ holdPending' = FALSE
    /\ UNCHANGED << now, up, online, gapPending, sentAt, offlineSent, live,
                    cursor, inflight, processed, verdict, verdictDue, submitted, expired,
                    downFrom, granted, crashes, disconnects >>

\* The host accepts the recommended extension on the welcome-back card.
HostExtend ==
    /\ up
    /\ \E h \in holds :
        /\ due' = IF h[1] < due /\ due <= h[2] THEN due + (h[2] - h[1]) ELSE due
        /\ granted' = granted + (due' - due)
        /\ holds' = holds \ {h}
    /\ UNCHANGED << now, up, online, gapPending, holdPending, sentAt,
                    offlineSent, live, cursor, inflight, processed, verdict, verdictDue,
                    submitted, expired, lastOnline, downFrom, windows, outages,
                    crashes, disconnects >>

\* The deadline tick. Expiry stands for the penalty: an offer strike or an
\* overdue decision. It never advances a round.
Expire ==
    /\ up /\ ~holdPending
    /\ ~gapPending \* expiry waits for the backfill
    /\ ~Held \* a held deadline waits for the host
    /\ now > due
    /\ ~submitted /\ ~expired
    /\ expired' = TRUE
    /\ UNCHANGED << now, up, online, gapPending, holdPending, sentAt,
                    offlineSent, live, cursor, inflight, processed, verdict, verdictDue,
                    submitted, due, lastOnline, downFrom, windows, outages,
                    holds, granted, crashes, disconnects >>

Next ==
    \/ Tick \/ Send \/ LiveEvent \/ Backfill
    \/ Disconnect \/ Reconnect \/ Crash \/ Restart
    \/ OutageHold \/ HostExtend \/ Expire

Spec ==
    /\ Init /\ [][Next]_vars
    /\ WF_vars(LiveEvent)
    /\ WF_vars(Backfill)
    /\ WF_vars(Reconnect)
    /\ WF_vars(Restart)
    /\ WF_vars(OutageHold)

(* Safety *)

ExactlyOnce == \A m \in Msgs : processed[m] <= 1

\* A message sent before the deadline is never rejected as late.
OnTimeAccepted == \A m \in Msgs : verdict[m] = "late" => sentAt[m] > verdictDue[m]

\* Every message at or before the cursor is processed, or the backfill holds it.
CursorSafe == \A m \in 1 .. cursor : processed[m] = 1 \/ m = inflight

\* No expiry at a deadline inside an outage, and no expiry while an on-time
\* file from a gap waits for the backfill.
NoPenaltyForOutage ==
    expired =>
        /\ \A w \in windows : w[3] = granted => ~(w[1] < due /\ due <= w[2])
        /\ \A m \in offlineSent : sentAt[m] > due

\* A deadline changes only by a host action.
DeadlineOnlyByHost == due = Due0 + granted

(* Liveness *)

NoLostMessage == \A m \in Msgs : (sentAt[m] /= NotSent) ~> (processed[m] = 1)
=============================================================================
