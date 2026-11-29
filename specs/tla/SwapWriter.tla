------------------------------ MODULE SwapWriter ------------------------------
(***************************************************************************)
(* Single-writer guard with a fencing epoch (fix/res-lease).               *)
(*                                                                         *)
(* One shared lease stands for the lock copies that every machine reads:   *)
(* the backup-folder lock and the Discord lease message. The lease holds   *)
(* the holder, the fencing epoch, and the last heartbeat time. view[m] is  *)
(* the epoch of the bot that runs on machine m (0 = the bot is off).       *)
(*                                                                         *)
(* Start refuses a fresh foreign lease and claims epoch + 1. Takeover      *)
(* claims epoch + 1 without the freshness check. Send(m) is fenced: the    *)
(* sender's epoch must equal the current lease epoch. Heartbeat renews a   *)
(* held lease and stops a bot that lost it. Crash stops a bot without a    *)
(* release (also a failed heartbeat write).                                *)
(*                                                                         *)
(* Abstraction: the fence reads the shared copy. With only the Discord     *)
(* lease, the code reads Discord at each heartbeat, not before each send;  *)
(* docs/FORMAL_METHODS.md records that window.                             *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Machines, MaxEpoch, MaxTime, Stale

NoMachine == "none"

VARIABLES lease, view, now, sendLog, preempted

vars == <<lease, view, now, sendLog, preempted>>

Fresh == lease.holder /= NoMachine /\ now - lease.hb < Stale

ForeignFresh(m) == Fresh /\ lease.holder /= m

Holds(m) == view[m] > 0 /\ view[m] = lease.epoch

TypeOK ==
    /\ lease \in [holder : Machines \cup {NoMachine},
                  epoch : 0 .. MaxEpoch,
                  hb : 0 .. MaxTime]
    /\ view \in [Machines -> 0 .. MaxEpoch]
    /\ now \in 0 .. MaxTime
    /\ sendLog \subseteq [m : Machines, e : 1 .. MaxEpoch,
                          cur : 0 .. MaxEpoch,
                          h : Machines \cup {NoMachine}]
    /\ preempted \in BOOLEAN

Init ==
    /\ lease = [holder |-> NoMachine, epoch |-> 0, hb |-> 0]
    /\ view = [m \in Machines |-> 0]
    /\ now = 0
    /\ sendLog = {}
    /\ preempted = FALSE

\* writer::claim through open_as_writer: refuse a fresh foreign copy.
Start(m) ==
    /\ view[m] = 0
    /\ lease.epoch < MaxEpoch
    /\ ~ForeignFresh(m)
    /\ preempted' = (preempted \/ ForeignFresh(m))
    /\ lease' = [holder |-> m, epoch |-> lease.epoch + 1, hb |-> now]
    /\ view' = [view EXCEPT ![m] = lease.epoch + 1]
    /\ UNCHANGED <<now, sendLog>>

\* writer::heartbeat and writer_lease::renew: renew a held lease.
Heartbeat(m) ==
    /\ Holds(m)
    /\ lease' = [lease EXCEPT !.hb = now]
    /\ UNCHANGED <<view, now, sendLog, preempted>>

\* A heartbeat that sees a newer epoch or another holder stops the bot.
LoseLease(m) ==
    /\ view[m] > 0
    /\ ~Holds(m)
    /\ view' = [view EXCEPT ![m] = 0]
    /\ UNCHANGED <<lease, now, sendLog, preempted>>

\* The clock; a lease without a heartbeat expires after Stale steps.
Expire ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<lease, view, sendLog, preempted>>

\* writer::take_over: typed confirmation, no freshness check. A bot that
\* runs on m keeps running at the new epoch (WriterFence::set_epoch).
Takeover(m) ==
    /\ lease.epoch < MaxEpoch
    /\ lease' = [holder |-> m, epoch |-> lease.epoch + 1, hb |-> now]
    /\ view' = [view EXCEPT ![m] = IF view[m] > 0 THEN lease.epoch + 1 ELSE 0]
    /\ UNCHANGED <<now, sendLog, preempted>>

\* DeliveryWorker::drain calls Db::still_writer before each send.
Send(m) ==
    /\ view[m] > 0
    /\ view[m] = lease.epoch
    /\ sendLog' = sendLog \cup
           {[m |-> m, e |-> view[m], cur |-> lease.epoch, h |-> lease.holder]}
    /\ UNCHANGED <<lease, view, now, preempted>>

\* The process stops, or a heartbeat write fails and the app stops the bot.
Crash(m) ==
    /\ view[m] > 0
    /\ view' = [view EXCEPT ![m] = 0]
    /\ UNCHANGED <<lease, now, sendLog, preempted>>

Next ==
    \/ Expire
    \/ \E m \in Machines :
        \/ Start(m)
        \/ Heartbeat(m)
        \/ LoseLease(m)
        \/ Takeover(m)
        \/ Send(m)
        \/ Crash(m)

Spec == Init /\ [][Next]_vars

\* Every send used the current epoch, and one epoch belongs to one machine.
SingleWriterSends ==
    /\ \A s \in sendLog : s.e = s.cur
    /\ \A s, t \in sendLog : s.e = t.e => s.m = t.m

\* Every send came from the lease holder.
NoSendWithoutLease == \A s \in sendLog : s.h = s.m

\* Only a takeover moves a lease away from a machine with a fresh heartbeat.
NoPreemptWhileFresh == ~preempted

\* No running bot holds an epoch newer than the lease.
ViewsBelowLease == \A m \in Machines : view[m] <= lease.epoch
=============================================================================
