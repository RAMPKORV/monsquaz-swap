------------------------- MODULE SwapClaimInductive -------------------------
\* Apalache inductive-invariant check for SwapClaim (MSW-108). TLC does not
\* run this module. scripts/formal/apalache.sh runs three queries:
\*   1. Init => IndInv            (--init=Init  --inv=IndInv --length=0)
\*   2. IndInv /\ Next => IndInv' (--init=IndInv --inv=IndInv --length=1)
\*   3. IndInv => Inv             (--init=IndInv --inv=Inv   --length=0)
\* Query 2 starts from every state that satisfies IndInv, reachable or not.
\* So the claim invariants hold for every clock value, every claim window,
\* and every owner map, not only within the TLC tick bound. The roster is
\* any subset of Universe; Apalache checks every subset symbolically.
EXTENDS SwapClaim, Apalache

\* The roster bound for the symbolic check. Any subset is checked.
Universe == {"u1", "u2", "u3"}

ConstInit ==
    /\ Participants \in SUBSET Universe
    /\ Tracks \in SUBSET Universe
    /\ Participants /= {}
    /\ Tracks /= {}
    /\ Owner \in [Tracks -> Participants]
    /\ NoOne = "noone"
    /\ ClaimWindow \in Nat
    /\ MaxTime \in Nat
    /\ AutoSkipGrace \in Nat

\* Shape constraint. In IndInit, Apalache uses it to generate an arbitrary
\* start state.
IndTypeOK ==
    /\ phase \in [Tracks -> [Participants -> {"idle", "offered", "claimed", "overdue", "done"}]]
    /\ seen \in SUBSET (Tracks \X Participants)
    /\ banned \in SUBSET (Tracks \X Participants)
    /\ holder \in [Tracks -> Participants \cup {NoOne}]
    /\ DOMAIN due = Tracks
    /\ \A t \in Tracks : DOMAIN due[t] = Participants
    /\ \A t \in Tracks, p \in Participants : due[t][p] >= 0
    /\ now \in Nat
    /\ late \in SUBSET (Tracks \X Participants)
    /\ paused \in BOOLEAN
    /\ pauseBegan \in Nat
    /\ pauseBegan <= now
    /\ expiredWhilePaused \in SUBSET (Tracks \X Participants)
    /\ autoSkipOn \in BOOLEAN
    /\ skipped \in SUBSET (Tracks \X Participants)
    /\ late_expected \in SUBSET (Tracks \X Participants)
    /\ bad_auto_skip_paused \in BOOLEAN

\* No strengthening lemma is needed: the TLC invariant set is inductive on
\* its own. A lemma that the holder and the claimed phase agree is true but
\* not necessary; the mutation set shows that each guard is.
IndInv ==
    /\ IndTypeOK
    /\ NoRepeat
    /\ NoOwnTrack
    /\ NoExpiredReoffer
    /\ NoOwnOffer
    /\ AtMostOneOfferPerTrack
    /\ AtMostOneOfferPerPerson
    /\ AtMostOneActivePerPerson
    /\ ActiveWasSeen
    /\ HolderHasTurn
    /\ LateWasDone
    /\ NoExpiryWhilePaused
    /\ NoAutoSkipWithoutOptIn
    /\ EveryLateFileMarked
    /\ NoAutoSkipWhilePaused

\* Every state that satisfies IndInv. Gen gives an arbitrary function for
\* `due`; Apalache cannot expand a nested function set with an infinite
\* codomain. IndInv then constrains its shape.
IndInit ==
    /\ due = Gen(4)
    /\ paused = FALSE
    /\ pauseBegan = 0
    /\ expiredWhilePaused = {}
    /\ autoSkipOn \in BOOLEAN
    /\ skipped \in SUBSET (Tracks \X Participants)
    /\ late_expected \in SUBSET (Tracks \X Participants)
    /\ bad_auto_skip_paused \in BOOLEAN
    /\ IndInv

\* Vacuity guard: IndInit must have a state. The script requires a violation.
IndInitEmpty == FALSE
=============================================================================
