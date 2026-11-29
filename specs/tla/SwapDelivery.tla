---------------------------- MODULE SwapDelivery ----------------------------
\* Design model for the durable delivery outbox.
\* It checks terminal safety: an enqueued effect is pending, acknowledged, or
\* failed with a host alert. Every acknowledgement refers to a sent effect, and
\* dedupe keys are unique.
\* It also checks crashes and duplicates. Discord counts the messages that it
\* stores for each effect. Every send carries the row nonce, and Discord stores
\* a repeated nonce once. A crash loses the in-flight responses, not the rows.
\* Real time, the backoff delay, Discord, SQLite, and the file store are
\* outside the model. The model assumes that the Discord nonce window covers
\* the gap between two sends of one row; the code documents that limit.
EXTENDS Naturals, Integers, FiniteSets, TLC

\* The @type comments are for Apalache (MSW-108). TLC ignores them.
CONSTANTS
    \* @type: Set(Str);
    Effects,
    \* @type: Set(Str);
    Keys,
    \* @type: Str -> Str;
    Key,
    \* @type: Int;
    MaxAttempts,
    \* @type: Int;
    MaxCrashes

ASSUME Effects # {}
ASSUME Keys # {}
ASSUME Key \in [Effects -> Keys]
ASSUME MaxAttempts \in Nat
ASSUME MaxAttempts > 0
ASSUME MaxCrashes \in Nat

VARIABLES
    \* @type: Set(Str);
    enqueued,
    \* @type: Set(Str);
    pending,
    \* @type: Set(Str);
    inflight,
    \* @type: Str -> Int;
    delivered,
    \* @type: Set(Str);
    acked,
    \* @type: Set(Str);
    failed,
    \* @type: Set(Str);
    alerted,
    \* @type: Str -> Int;
    attempts,
    \* @type: Bool;
    up,
    \* @type: Int;
    crashes

vars == <<enqueued, pending, inflight, delivered, acked, failed, alerted,
          attempts, up, crashes>>

\* An effect that Discord stored at least once.
sent == {e \in Effects : delivered[e] > 0}

Init ==
    /\ enqueued = {}
    /\ pending = {}
    /\ inflight = {}
    /\ delivered = [e \in Effects |-> 0]
    /\ acked = {}
    /\ failed = {}
    /\ alerted = {}
    /\ attempts = [e \in Effects |-> 0]
    /\ up = TRUE
    /\ crashes = 0

Enqueue(e) ==
    /\ e \in Effects
    /\ e \notin enqueued
    /\ \A other \in enqueued : Key[other] /= Key[e]
    /\ enqueued' = enqueued \cup {e}
    /\ pending' = pending \cup {e}
    /\ UNCHANGED <<inflight, delivered, acked, failed, alerted, attempts, up,
                   crashes>>

\* One send with the row nonce. Discord stores the message unless it already
\* stored the same nonce. The response is in flight until Ack or Retry.
Send(e) ==
    /\ up
    /\ e \in pending
    /\ e \notin inflight
    /\ attempts[e] < MaxAttempts
    /\ delivered' = [delivered EXCEPT ![e] =
                        IF delivered[e] > 0 THEN delivered[e] ELSE delivered[e] + 1]
    /\ inflight' = inflight \cup {e}
    /\ attempts' = [attempts EXCEPT ![e] = attempts[e] + 1]
    /\ UNCHANGED <<enqueued, pending, acked, failed, alerted, up, crashes>>

\* The response arrives. The worker marks the row sent.
Ack(e) ==
    /\ up
    /\ e \in inflight
    /\ e \in pending
    /\ pending' = pending \ {e}
    /\ acked' = acked \cup {e}
    /\ inflight' = inflight \ {e}
    /\ UNCHANGED <<enqueued, delivered, failed, alerted, attempts, up, crashes>>

\* The response is lost or the send failed. The row stays pending with
\* backoff.
Retry(e) ==
    /\ up
    /\ e \in inflight
    /\ inflight' = inflight \ {e}
    /\ UNCHANGED <<enqueued, pending, delivered, acked, failed, alerted,
                   attempts, up, crashes>>

\* The retry budget is spent. The implementation marks the row failed and
\* queues a host alert in the same transaction.
Fail(e) ==
    /\ up
    /\ e \in pending
    /\ e \notin inflight
    /\ attempts[e] = MaxAttempts
    /\ pending' = pending \ {e}
    /\ failed' = failed \cup {e}
    /\ alerted' = alerted \cup {e}
    /\ UNCHANGED <<enqueued, inflight, delivered, acked, attempts, up, crashes>>

\* The app stops. Every in-flight response is lost; Discord may have stored
\* the message.
Crash ==
    /\ up
    /\ crashes < MaxCrashes
    /\ up' = FALSE
    /\ crashes' = crashes + 1
    /\ inflight' = {}
    /\ pending' = pending \* SQLite keeps every row across a crash.
    /\ UNCHANGED <<enqueued, delivered, acked, failed, alerted, attempts>>

Restart ==
    /\ ~up
    /\ up' = TRUE
    /\ UNCHANGED <<enqueued, pending, inflight, delivered, acked, failed,
                   alerted, attempts, crashes>>

Next ==
    \/ \E e \in Effects : Enqueue(e)
    \/ \E e \in Effects : Send(e)
    \/ \E e \in Effects : Ack(e)
    \/ \E e \in Effects : Retry(e)
    \/ \E e \in Effects : Fail(e)
    \/ Crash
    \/ Restart

\* The worker drains at startup and on a timer, and the app restarts.
Fairness ==
    /\ \A e \in Effects : WF_vars(Send(e))
    /\ \A e \in Effects : WF_vars(Ack(e) \/ Retry(e))
    /\ \A e \in Effects : WF_vars(Fail(e))
    /\ WF_vars(Restart)

Spec == Init /\ [][Next]_vars /\ Fairness

TypeOK ==
    /\ enqueued \subseteq Effects
    /\ pending \subseteq Effects
    /\ inflight \subseteq pending
    /\ delivered \in [Effects -> Nat]
    /\ acked \subseteq Effects
    /\ failed \subseteq Effects
    /\ alerted \subseteq Effects
    /\ attempts \in [Effects -> Nat]
    /\ up \in BOOLEAN
    /\ crashes \in 0 .. MaxCrashes

SentWereEnqueued == sent \subseteq enqueued

AckedWereSent == acked \subseteq sent

AckedWereEnqueued == acked \subseteq enqueued

NoLostEffect == enqueued = pending \cup acked \cup failed

FailedWereEnqueued == failed \subseteq enqueued

FailedWereAlerted == failed \subseteq alerted

TerminalExclusive == acked \cap failed = {}

UniqueKeys ==
    \A left, right \in enqueued :
        Key[left] = Key[right] => left = right

AttemptsBounded ==
    \A e \in Effects : attempts[e] <= MaxAttempts

\* Retries and crashes never give a recipient a second copy.
NoDuplicateDelivery ==
    \A e \in Effects : delivered[e] <= 1

Inv ==
    /\ TypeOK
    /\ SentWereEnqueued
    /\ AckedWereSent
    /\ AckedWereEnqueued
    /\ NoLostEffect
    /\ FailedWereEnqueued
    /\ FailedWereAlerted
    /\ TerminalExclusive
    /\ UniqueKeys
    /\ AttemptsBounded
    /\ NoDuplicateDelivery

\* Every enqueued effect ends acknowledged or failed with an alert.
EventuallyTerminal ==
    \A e \in Effects : (e \in enqueued) ~> (e \in acked \cup failed)
=============================================================================
