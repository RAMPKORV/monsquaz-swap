------------------------ MODULE SwapDeliveryInductive ------------------------
\* Apalache inductive-invariant check for SwapDelivery (MSW-108). TLC does
\* not run this module. scripts/formal/apalache.sh runs the same three
\* queries as for SwapClaimInductive. Query 2 starts from every state that
\* satisfies IndInv, so the delivery invariants hold for every attempt budget,
\* every crash budget, and every key map, not only within the TLC bounds. The
\* effect set is any subset of Universe.
EXTENDS SwapDelivery, Apalache

\* The effect bound for the symbolic check. Any subset is checked.
Universe == {"e1", "e2", "e3", "e4"}

ConstInit ==
    /\ Effects \in SUBSET Universe
    /\ Keys \in SUBSET {"k1", "k2", "k3"}
    /\ Effects /= {}
    /\ Keys /= {}
    /\ Key \in [Effects -> Keys]
    /\ MaxAttempts \in Nat
    /\ MaxAttempts > 0
    /\ MaxCrashes \in Nat

\* Shape constraint. In IndInit, Apalache uses it to generate an arbitrary
\* start state.
IndTypeOK ==
    /\ enqueued \in SUBSET Effects
    /\ pending \in SUBSET Effects
    /\ inflight \in SUBSET Effects
    /\ inflight \subseteq pending
    /\ DOMAIN delivered = Effects
    /\ \A e \in Effects : delivered[e] >= 0
    /\ acked \in SUBSET Effects
    /\ failed \in SUBSET Effects
    /\ alerted \in SUBSET Effects
    /\ DOMAIN attempts = Effects
    /\ \A e \in Effects : attempts[e] >= 0
    /\ up \in BOOLEAN
    /\ crashes \in Nat
    /\ crashes <= MaxCrashes

\* Strengthening lemmas. Without them, Ack on an unsent in-flight row breaks
\* AckedWereSent, and Ack or Fail on a terminal row breaks TerminalExclusive.
InflightWasSent == inflight \subseteq sent
PendingNotTerminal == pending \cap (acked \cup failed) = {}

IndInv ==
    /\ IndTypeOK
    /\ InflightWasSent
    /\ PendingNotTerminal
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

\* Every state that satisfies IndInv. Gen gives arbitrary counter functions;
\* IndInv then constrains their shape.
IndInit ==
    /\ delivered = Gen(4)
    /\ attempts = Gen(4)
    /\ IndInv

\* Vacuity guard: IndInit must have a state. The script requires a violation.
IndInitEmpty == FALSE
=============================================================================
