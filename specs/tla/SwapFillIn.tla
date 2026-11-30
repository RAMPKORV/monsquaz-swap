---------------------------- MODULE SwapFillIn ----------------------------
\* Design model for the classic fill-in chain and the leave/restore rules.
\*
\* The model covers D-050 (two tiers), D-063 (one extra turn per person per
\* round), D-064 (auto-chain falls to tier 2 before the host), D-068 (restore
\* invitation expires), D-069 (claim window and edit due time), and D-070
\* (host list with no fixed cap). It does not model Discord, SQLite, files,
\* the UI, or real time. Claim and edit windows use a bounded logical clock.
\*
\* The bound is one planned offer per exchange round and at most one active
\* fill-in offer. History lives in small ledgers: seen pairs, regular seen
\* pairs, extra turns, and resolved_tracks cells. A terminal offer keeps its
\* own claim and edit facts until a new offer overwrites it. This is enough
\* for every safety property and keeps the TLC state graph small. The real
\* plan can give one person several turns in a round; the model covers one
\* live offer and records an earlier completed turn as InitialSeen and
\* InitialFinished.
\*
\* The windows follow the engine:
\*   planned turn: claim window and edit due = the round deadline;
\*   chain or host-list offer: a separate claim window, then an edit window
\*     that starts at the claim;
\*   host appointment: the host-set due time is the claim deadline and the
\*     due time, and a claim keeps it.
\* A gap is a planned cell that has no offer: the plan gives it to no one, the
\* planned person left before the round opened, or the pair is already seen.
\* A hole is a planned cell whose person cannot take a turn now but did not
\* leave: the person is paused, has no seed, or is at the claim cap. The round
\* opens for everyone else, and the hole becomes a record with the status
\* skipped_before_claim (D-052). The record does not mark the pair seen, and it
\* starts the same fill-in flow as a stranded assignment.
\* An auto-chain starts only from a stranded assignment, because
\* on_slot_stranded is the only entry point. A gap can be host-listed or
\* host-appointed. Exhaust opens a host decision only when a stranded
\* assignment exists, so a hole opens a decision and a gap does not.
\*
\* The model checks the default ReofferAfterExpiry::Never policy: an expired
\* pair is never offered again. The after-cooldown, last-resort, and
\* host-decides policies are outside the bound. RoundWindow stands for both
\* the round window and the final-round window. The model keeps one chain at a
\* time; the engine can have one active chain per slot.
EXTENDS Naturals, Integers, FiniteSets, Sequences, TLC

CONSTANTS Participants, Tracks, Rounds, Owner, Plan, Tier1,
          HandoffCap, RoundWindow, FillInClaimWindow, FillInEditWindow,
          HostDue, RestoreWindow,
          AutoChainOffers, HostList, MaxTime, NoOne,
          InitialSeen, InitialFinished, Unavailable

ASSUME Participants # {}
ASSUME Tracks # {}
ASSUME Rounds # {}
ASSUME NoOne \notin Participants
ASSUME Owner \in [Tracks -> Participants \cup {NoOne}]
ASSUME Plan \in [Rounds -> [Tracks -> Participants \cup {NoOne}]]
ASSUME Tier1 \subseteq Participants
ASSUME Unavailable \subseteq Participants
ASSUME HandoffCap \in Nat
ASSUME RoundWindow \in Nat
ASSUME FillInClaimWindow \in Nat
ASSUME FillInEditWindow \in Nat
ASSUME HostDue \in Nat
ASSUME RestoreWindow \in Nat
ASSUME AutoChainOffers \in Nat
ASSUME AutoChainOffers > 0
ASSUME HostList \in Seq(Participants)
ASSUME Len(HostList) > 0
ASSUME \A i \in 1..Len(HostList) :
          \A j \in 1..Len(HostList) :
            i /= j => HostList[i] /= HostList[j]
ASSUME MaxTime \in Nat
ASSUME MaxTime > RestoreWindow

VARIABLES now, membership, round, opened, host_opened,
          planned, fill, chain,
          seen, regular_seen, extra_used, budget_used,
          resolved_tracks, decision, expired,
          restore_person, restore_status, restore_at, restore_answer_at,
          restored_round

vars == <<now, membership, round, opened, host_opened,
          planned, fill, chain,
          seen, regular_seen, extra_used, budget_used,
          resolved_tracks, decision, expired,
          restore_person, restore_status, restore_at, restore_answer_at,
          restored_round>>

NoTime == -1
NoDecision == <<NoOne, NoOne>>
NoOffer ==
    [ track |-> CHOOSE t \in Tracks : TRUE,
      round |-> CHOOSE r \in Rounds : TRUE,
      person |-> CHOOSE p \in Participants : TRUE,
      tier |-> 0,
      source |-> "none",
      status |-> "none",
      claim_by |-> 0,
      due |-> NoTime,
      claimed_at |-> NoTime,
      ended_at |-> NoTime,
      tier1_open |-> FALSE ]

Cells == Rounds \X Tracks
Pairs == Tracks \X Participants
InitialTracks == { pair[1] : pair \in InitialSeen }

\* The plan can give one person more turns in the first exchange round than
\* the one live offer that the model tracks. InitialSeen and InitialFinished
\* record an earlier planned turn in that round as a completed fact. It is
\* seen, it counts toward the handoff budget, and its track is resolved.
ASSUME InitialSeen \subseteq Pairs
ASSUME InitialFinished \subseteq Rounds \X Participants
ASSUME \A pair \in InitialFinished :
          \E t \in Tracks : <<t, pair[2]>> \in InitialSeen

ActiveStatuses == {"offered", "claimed"}
SeenStatuses == {"claimed", "submitted", "skipped_after_claim"}
TerminalStatuses == {"skipped_before_claim", "skipped_after_claim", "expired"}
OfferStatuses == {"offered", "claimed", "submitted",
                  "skipped_before_claim", "skipped_after_claim", "expired"}
Sources == {"planned", "chain", "list", "appoint"}

DummyCell == <<CHOOSE r \in Rounds : TRUE, CHOOSE t \in Tracks : TRUE>>

IdleChain ==
    [ status |-> "idle",
      cell |-> DummyCell,
      flow |-> "auto",
      offers |-> 0,
      tried |-> {},
      first_tier |-> 0,
      first_tier1_open |-> FALSE,
      has_offer |-> FALSE ]

MaxOf(a, b) == IF a >= b THEN a ELSE b

\* The largest claim window and the largest edit window in the config.
MaxClaimWindow == MaxOf(RoundWindow, MaxOf(FillInClaimWindow, HostDue))
MaxEditWindow == MaxOf(RoundWindow, MaxOf(FillInEditWindow, HostDue))

Init ==
    /\ now = 0
    /\ membership = [p \in Participants |-> "active"]
    /\ round = -1
    /\ opened = {}
    /\ host_opened = {}
    /\ planned = NoOffer
    /\ fill = NoOffer
    /\ chain = IdleChain
    /\ seen = InitialSeen
    /\ regular_seen = InitialSeen
    /\ extra_used = {}
    /\ budget_used = [p \in Participants |->
                         Cardinality({ pair \in InitialSeen : pair[2] = p })]
    /\ resolved_tracks = InitialTracks
    /\ expired = {}
    /\ decision = NoDecision
    /\ restore_person = NoOne
    /\ restore_status = "none"
    /\ restore_at = 0
    /\ restore_answer_at = NoTime
    /\ restored_round = [p \in Participants |-> NoTime]

\* ---------------------------------------------------------------------------
\* Offer shape and derived facts
\* ---------------------------------------------------------------------------

OfferOK(o) ==
    /\ o.round \in Rounds
    /\ o.track \in Tracks
    /\ o.person \in Participants
    /\ o.tier \in {0, 1, 2}
    /\ o.source \in {"none"} \cup Sources
    /\ o.status \in {"none"} \cup OfferStatuses
    /\ o.claim_by \in 0..(MaxTime + MaxClaimWindow)
    /\ o.due \in (-1)..(MaxTime + MaxEditWindow)
    /\ o.claimed_at \in (-1)..MaxTime
    /\ o.ended_at \in (-1)..MaxTime
    /\ o.tier1_open \in BOOLEAN

HasActiveOffer(p) ==
    \/ (planned /= NoOffer
        /\ planned.person = p
        /\ planned.status \in ActiveStatuses)
    \/ (fill /= NoOffer
        /\ fill.person = p
        /\ fill.status \in ActiveStatuses)

CellActive(cell) ==
    \/ (planned /= NoOffer
        /\ planned.round = cell[1]
        /\ planned.track = cell[2]
        /\ planned.status \in ActiveStatuses)
    \/ (fill /= NoOffer
        /\ fill.round = cell[1]
        /\ fill.track = cell[2]
        /\ fill.status \in ActiveStatuses)

\* A cell whose offer ended without a claim or a submission. The engine enters
\* the fill-in chain from such a row only: on_slot_stranded is the only hook.
StrandedAssignment(cell) ==
    /\ cell[1] = round
    /\ cell[2] \notin resolved_tracks
    /\ ~CellActive(cell)
    /\ \/ (planned /= NoOffer
           /\ planned.round = cell[1]
           /\ planned.track = cell[2]
           /\ planned.status \in TerminalStatuses)
       \/ (fill /= NoOffer
           /\ fill.round = cell[1]
           /\ fill.track = cell[2]
           /\ fill.status \in TerminalStatuses)

StrandedPerson(cell) ==
    IF fill /= NoOffer
       /\ fill.round = cell[1]
       /\ fill.track = cell[2]
       /\ fill.status \in TerminalStatuses
    THEN fill.person
    ELSE planned.person

\* A planned cell with no offer. The plan gives the cell to no one, or the
\* planned person left before the round opened. A gap has no assignment row.
GapCell(cell) ==
    LET holder == Plan[cell[1]][cell[2]]
    IN /\ cell[1] = round
       /\ cell[2] \notin resolved_tracks
       /\ ~CellActive(cell)
       /\ ~StrandedAssignment(cell)
       /\ IF holder = NoOne THEN TRUE
          ELSE \/ membership[holder] = "left"
               \/ <<cell[2], holder>> \in seen

AvailableForFill(cell) ==
    StrandedAssignment(cell) \/ GapCell(cell)

FinishedTurn(p, r) ==
    <<r, p>> \in InitialFinished
    \/ (planned /= NoOffer
        /\ planned.person = p
        /\ planned.round = r
        /\ planned.tier = 0
        /\ planned.status = "submitted")

PlanGivesTrack(p, t) ==
    \E r \in Rounds : Plan[r][t] = p

HasPlannedCell(r) ==
    \E t \in Tracks : Plan[r][t] /= NoOne

PlannedTrack(r) ==
    IF HasPlannedCell(r)
    THEN CHOOSE t \in Tracks : Plan[r][t] /= NoOne
    ELSE CHOOSE t \in Tracks : TRUE

PlannedPerson(r) ==
    IF HasPlannedCell(r) THEN Plan[r][PlannedTrack(r)]
    ELSE NoOne

\* The engine opens a planned offer when the person is active, does not own
\* the track, and has not seen it. A person who cannot take a turn now is in
\* Unavailable, and the cell becomes a hole. The model does not check readiness
\* or plan generation.
CanPlan(r, t) ==
    LET p == Plan[r][t]
    IN IF p = NoOne THEN FALSE
       ELSE /\ membership[p] = "active"
            /\ p \notin Unavailable
            /\ p /= Owner[t]
            /\ <<t, p>> \notin seen

\* A planned cell whose person cannot take a turn now, and who did not leave.
\* The cell becomes a hole with a skipped_before_claim record (D-052).
PlannedUnavailable(r) ==
    LET t == PlannedTrack(r)
        p == Plan[r][t]
    IN /\ HasPlannedCell(r)
       /\ p /= NoOne
       /\ membership[p] = "active"
       /\ p \in Unavailable
       /\ p /= Owner[t]
       /\ <<t, p>> \notin seen

PlannedPossible(r) ==
    HasPlannedCell(r) /\ CanPlan(r, PlannedTrack(r))

EligibleBase(cell, p) ==
    /\ membership[p] = "active"
    /\ p /= Owner[cell[2]]
    /\ <<cell[2], p>> \notin seen
    /\ <<cell[2], p>> \notin expired
    /\ ~HasActiveOffer(p)
    /\ ~CellActive(cell)

Tier1Candidates(cell, tried) ==
    { p \in Participants :
        /\ p \in Tier1
        /\ EligibleBase(cell, p)
        /\ budget_used[p] < HandoffCap
        /\ p \notin tried }

Tier2Candidates(cell, tried) ==
    { p \in Participants :
        /\ p \notin Tier1
        /\ EligibleBase(cell, p)
        /\ FinishedTurn(p, cell[1])
        /\ <<cell[1], p>> \notin extra_used
        /\ ~PlanGivesTrack(p, cell[2])
        /\ p \notin tried }

\* The first host-list entry that the engine can offer now. Earlier entries
\* are tried or passed over. A tier-2 entry waits while an untried tier-1
\* person is eligible. The index is 0 when the list has no usable entry.
HostListChoice(cell, tried) ==
    LET t1 == Tier1Candidates(cell, tried)
        t2 == Tier2Candidates(cell, tried)
        best == IF t1 /= {} THEN t1 ELSE t2
        usable == { i \in 1..Len(HostList) :
                     /\ HostList[i] \notin tried
                     /\ HostList[i] \in best
                     /\ \A j \in 1..(i-1) :
                           HostList[j] \in tried \/ HostList[j] \notin best }
    IN IF usable = {} THEN 0 ELSE CHOOSE i \in usable : TRUE

\* The host-list entries before the chosen one that are not eligible now.
\* The engine marks those people as tried and never offers to them.
HostListPassed(cell, i, tried) ==
    IF i = 0 THEN {}
    ELSE LET t1 == Tier1Candidates(cell, tried)
             t2 == Tier2Candidates(cell, tried)
         IN { HostList[j] :
                j \in { k \in 1..(i-1) :
                          HostList[k] \notin tried
                          /\ HostList[k] \notin t1 \cup t2 } }

\* The engine scans the whole list before it exhausts the chain. It marks
\* every untried entry that is not eligible now as tried.
HostListUnusable(cell, tried) ==
    LET t1 == Tier1Candidates(cell, tried)
        t2 == Tier2Candidates(cell, tried)
    IN { HostList[i] :
           i \in { k \in 1..Len(HostList) :
                     HostList[k] \notin tried
                     /\ HostList[k] \notin t1 \cup t2 } }

PlannedRecord(r, t, p) ==
    [ track |-> t,
      round |-> r,
      person |-> p,
      tier |-> 0,
      source |-> "planned",
      status |-> "offered",
      claim_by |-> now + RoundWindow,
      due |-> now + RoundWindow,
      claimed_at |-> NoTime,
      ended_at |-> NoTime,
      tier1_open |-> FALSE ]

FillRecord(t, p, r, tier, t1open, source) ==
    [ track |-> t,
      round |-> r,
      person |-> p,
      tier |-> tier,
      source |-> source,
      status |-> "offered",
      claim_by |-> now + FillInClaimWindow,
      due |-> now + FillInEditWindow,
      claimed_at |-> NoTime,
      ended_at |-> NoTime,
      tier1_open |-> t1open ]

AppointRecord(t, p, r, tier, t1open) ==
    [ track |-> t,
      round |-> r,
      person |-> p,
      tier |-> tier,
      source |-> "appoint",
      status |-> "offered",
      claim_by |-> now + HostDue,
      due |-> now + HostDue,
      claimed_at |-> NoTime,
      ended_at |-> NoTime,
      tier1_open |-> t1open ]

SkippedStatus(was_claimed) ==
    IF was_claimed THEN "skipped_after_claim" ELSE "skipped_before_claim"

\* The record of a hole: a planned cell whose person cannot take a turn now.
\* The status is terminal, so the fill-in flow treats the cell as stranded. The
\* record does not mark the pair seen.
HoleRecord(r, t, p) ==
    [ PlannedRecord(r, t, p) EXCEPT !.status = "skipped_before_claim" ]

\* ---------------------------------------------------------------------------
\* Round open and the planned turn
\* ---------------------------------------------------------------------------

HostOpenRound(r) ==
    /\ r \in Rounds
    /\ r = round + 1
    /\ (planned = NoOffer \/ planned.status \notin ActiveStatuses)
    /\ ~(fill /= NoOffer /\ fill.status \in ActiveStatuses)
    /\ LET t == PlannedTrack(r)
           p == PlannedPerson(r)
           can == PlannedPossible(r)
           hole == PlannedUnavailable(r)
       IN /\ opened' = opened \cup {r}
          /\ host_opened' = host_opened \cup {r}
          /\ round' = r
          /\ planned' = (IF can THEN PlannedRecord(r, t, p)
                         ELSE IF hole THEN HoleRecord(r, t, p)
                         ELSE NoOffer)
          /\ fill' = NoOffer
          /\ chain' = IdleChain
          /\ decision' = NoDecision
          /\ resolved_tracks' =
                 IF round = -1 THEN InitialTracks ELSE {}
          /\ UNCHANGED <<expired, now, membership, seen, regular_seen,
                          extra_used, budget_used, restore_person, restore_status,
                          restore_at, restore_answer_at, restored_round>>

\* The round open opens a fill-in card for a hole (D-052). This is the
\* host-appoints flow of on_slot_stranded: the host gets one card per hole. A
\* genuine planned skip opens no card, and neither does a cell that already has
\* an offer or a resolution. The model keeps one decision slot, so the card
\* opens only while no chain holds it.
OpenHoleCard ==
    /\ planned /= NoOffer
    /\ planned.source = "planned"
    /\ planned.status = "skipped_before_claim"
    /\ planned.person \in Unavailable
    /\ planned.round = round
    /\ decision = NoDecision
    /\ chain.status = "idle"
    /\ StrandedAssignment(<<planned.round, planned.track>>)
    /\ decision' = <<planned.round, planned.track>>
    /\ UNCHANGED <<now, membership, round, opened, host_opened, planned, fill,
                    chain, seen, regular_seen, extra_used, budget_used,
                    resolved_tracks, expired, restore_person, restore_status,
                    restore_at, restore_answer_at, restored_round>>

\* A disabled action. The mutation set enables it to show that the model has no
\* silent round advance: only HostOpenRound may change round and opened.
AutoAdvance ==
    /\ FALSE \* MUTATION HOOK: auto round advance stays disabled
    /\ round + 1 \in Rounds
    /\ opened' = opened \cup {round + 1}
    /\ round' = round + 1
    /\ UNCHANGED <<expired, now, membership, host_opened, planned, fill, chain,
                    seen, regular_seen, extra_used, budget_used,
                    resolved_tracks, decision, restore_person, restore_status, restore_at,
                    restore_answer_at, restored_round>>

\* ---------------------------------------------------------------------------
\* Fill-in chains
\* ---------------------------------------------------------------------------

\* The engine starts an auto-chain only from a stranded assignment. It
\* pre-tries the person who held the stranded offer. A gap has no assignment
\* row, so an auto-chain cannot start from a gap.
StartAutoChain(cell) ==
    /\ cell \in Cells
    /\ cell[1] = round
    /\ chain.status = "idle"
    /\ decision = NoDecision
    /\ StrandedAssignment(cell)
    /\ ~(fill /= NoOffer /\ fill.status \in ActiveStatuses)
    /\ chain' = [ status |-> "auto",
                  cell |-> cell,
                  flow |-> "auto",
                  offers |-> 0,
                  tried |-> {StrandedPerson(cell)},
                  first_tier |-> 0,
                  first_tier1_open |-> FALSE,
                  has_offer |-> FALSE ]
    /\ UNCHANGED <<expired, now, membership, round, opened, host_opened,
                    planned, fill, seen, regular_seen, extra_used,
                    budget_used, resolved_tracks, decision,
                    restore_person, restore_status, restore_at, restore_answer_at,
                    restored_round>>

\* The host orders a list for a stranded cell or a gap.
StartHostList(cell) ==
    /\ cell \in Cells
    /\ cell[1] = round
    /\ chain.status \in {"idle", "auto", "host_list", "exhausted", "filled"}
    /\ ~chain.has_offer
    /\ (chain.status = "idle" \/ chain.cell = cell)
    /\ AvailableForFill(cell)
    /\ ~(fill /= NoOffer /\ fill.status \in ActiveStatuses)
    /\ chain' = [ status |-> "host_list",
                  cell |-> cell,
                  flow |-> "host_list",
                  offers |-> 0,
                  tried |-> {},
                  first_tier |-> 0,
                  first_tier1_open |-> FALSE,
                  has_offer |-> FALSE ]
    /\ decision' = NoDecision
    /\ UNCHANGED <<expired, now, membership, round, opened, host_opened,
                    planned, fill, seen, regular_seen, extra_used,
                    budget_used, resolved_tracks,
                    restore_person, restore_status, restore_at, restore_answer_at,
                    restored_round>>

AutoOfferTier1 ==
    LET t1 == Tier1Candidates(chain.cell, chain.tried)
    IN /\ chain.status = "auto"
       /\ ~chain.has_offer
       /\ chain.offers < AutoChainOffers
       /\ t1 /= {}
       /\ \E p \in t1 :
            /\ fill' = FillRecord(chain.cell[2], p, chain.cell[1], 1, TRUE, "chain")
            /\ chain' = [ chain EXCEPT
                            !.offers = chain.offers + 1,
                            !.tried = chain.tried \cup {p},
                            !.has_offer = TRUE,
                            !.first_tier =
                                IF chain.offers = 0 THEN 1 ELSE chain.first_tier,
                            !.first_tier1_open =
                                IF chain.offers = 0 THEN TRUE
                                ELSE chain.first_tier1_open ]
            /\ UNCHANGED <<expired, now, membership, round, opened, host_opened,
                            planned, seen, regular_seen, extra_used,
                            budget_used, resolved_tracks, decision,
                            restore_person, restore_status, restore_at, restore_answer_at,
                            restored_round>>

AutoOfferTier2 ==
    LET t1 == Tier1Candidates(chain.cell, chain.tried)
        t2 == Tier2Candidates(chain.cell, chain.tried)
    IN /\ chain.status = "auto"
       /\ ~chain.has_offer
       /\ chain.offers < AutoChainOffers
       /\ t1 = {}
       /\ \E p \in t2 :
            /\ fill' = FillRecord(chain.cell[2], p, chain.cell[1], 2, t1 /= {}, "chain")
            /\ chain' = [ chain EXCEPT
                            !.offers = chain.offers + 1,
                            !.tried = chain.tried \cup {p},
                            !.has_offer = TRUE,
                            !.first_tier =
                                IF chain.offers = 0 THEN 2 ELSE chain.first_tier,
                            !.first_tier1_open =
                                IF chain.offers = 0 THEN (t1 /= {})
                                ELSE chain.first_tier1_open ]
            /\ UNCHANGED <<expired, now, membership, round, opened, host_opened,
                            planned, seen, regular_seen, extra_used,
                            budget_used, resolved_tracks, decision,
                            restore_person, restore_status, restore_at, restore_answer_at,
                            restored_round>>

\* The chain made its offer budget or found no candidate. Exhaust opens a
\* host decision for a stranded assignment. It opens no decision for a gap.
AutoExhaust ==
    /\ chain.status = "auto"
    /\ ~chain.has_offer
    /\ \/ chain.offers >= AutoChainOffers
       \/ (Tier1Candidates(chain.cell, chain.tried) = {}
           /\ Tier2Candidates(chain.cell, chain.tried) = {})
    /\ chain' = [ chain EXCEPT !.status = "exhausted",
                                !.has_offer = FALSE ]
    /\ decision' = chain.cell
    /\ UNCHANGED <<expired, now, membership, round, opened, host_opened, planned,
                    fill, seen, regular_seen, extra_used,
                    budget_used, resolved_tracks,
                    restore_person, restore_status, restore_at,
                    restore_answer_at, restored_round>>

HostListOffer ==
    /\ chain.status = "host_list"
    /\ ~chain.has_offer
    /\ chain.offers < Len(HostList)
    /\ LET i == HostListChoice(chain.cell, chain.tried)
           t1 == Tier1Candidates(chain.cell, chain.tried)
           p == IF i = 0 THEN NoOne ELSE HostList[i]
           tier == IF p \in t1 THEN 1 ELSE 2
           passed == HostListPassed(chain.cell, i, chain.tried)
       IN /\ i /= 0
          /\ fill' = FillRecord(chain.cell[2], p, chain.cell[1], tier, t1 /= {}, "list")
          /\ chain' = [ chain EXCEPT
                          !.offers = chain.offers + 1,
                          !.tried = chain.tried \cup passed \cup {p},
                          !.has_offer = TRUE,
                          !.first_tier =
                              IF chain.offers = 0 THEN tier
                              ELSE chain.first_tier,
                          !.first_tier1_open =
                              IF chain.offers = 0 THEN (t1 /= {})
                              ELSE chain.first_tier1_open ]
          /\ UNCHANGED <<expired, now, membership, round, opened, host_opened,
                          planned, seen, regular_seen,
                          extra_used, budget_used, resolved_tracks, decision,
                          restore_person, restore_status, restore_at, restore_answer_at,
                          restored_round>>

HostListExhaust ==
    /\ chain.status = "host_list"
    /\ ~chain.has_offer
    /\ \/ chain.offers >= Len(HostList)
       \/ HostListChoice(chain.cell, chain.tried) = 0
    /\ chain' = [ chain EXCEPT !.status = "exhausted",
                                !.has_offer = FALSE,
                                !.tried = chain.tried \cup
                                          HostListUnusable(chain.cell, chain.tried) ]
    /\ decision' = IF StrandedAssignment(chain.cell)
                   THEN chain.cell ELSE NoDecision
    /\ UNCHANGED <<expired, now, membership, round, opened, host_opened, planned,
                    fill, seen, regular_seen, extra_used,
                    budget_used, resolved_tracks,
                    restore_person, restore_status, restore_at,
                    restore_answer_at, restored_round>>

\* The host appoints one person to a stranded cell or a gap. The host-set due
\* time is the claim deadline and the edit due time. A claim keeps it.
HostAppoint(cell, p) ==
    /\ cell \in Cells
    /\ cell[1] = round
    /\ AvailableForFill(cell)
    /\ ~chain.has_offer
    /\ (chain.status = "idle" \/ chain.cell = cell)
    /\ ~(fill /= NoOffer /\ fill.status \in ActiveStatuses)
    /\ LET t1 == Tier1Candidates(cell, {})
           t2 == Tier2Candidates(cell, {})
           tier == IF p \in t1 THEN 1 ELSE 2
       IN /\ \/ p \in t1
             \/ (t1 = {} /\ p \in t2)
          /\ fill' = AppointRecord(cell[2], p, cell[1], tier, t1 /= {})
          /\ chain' = IdleChain
          /\ decision' = NoDecision
          /\ UNCHANGED <<expired, now, membership, round, opened, host_opened,
                          planned, seen, regular_seen,
                          extra_used, budget_used, resolved_tracks,
                          restore_person, restore_status, restore_at, restore_answer_at,
                          restored_round>>

\* The host passes a stranded cell. The track moves on unchanged. A gap has
\* no host decision, so the host cannot pass it.
PassGap(cell) ==
    /\ decision = cell
    /\ ~chain.has_offer
    /\ StrandedAssignment(cell)
    /\ resolved_tracks' = resolved_tracks \cup {cell[2]}
    /\ decision' = NoDecision
    /\ chain' = IdleChain
    /\ UNCHANGED <<expired, now, membership, round, opened, host_opened, planned,
                    fill, seen, regular_seen, extra_used,
                    budget_used, restore_person, restore_status, restore_at,
                    restore_answer_at, restored_round>>

\* ---------------------------------------------------------------------------
\* Offer lifecycle
\* ---------------------------------------------------------------------------

ClaimPlanned ==
    LET o == planned
    IN /\ o /= NoOffer
       /\ o.source = "planned"
       /\ o.status = "offered"
       /\ now <= o.claim_by
       /\ membership[o.person] = "active"
       /\ <<o.track, o.person>> \notin seen
       /\ planned' = [ o EXCEPT
                          !.status = "claimed",
                          !.claimed_at = now ]
       /\ seen' = seen \cup {<<o.track, o.person>>}
       /\ regular_seen' = regular_seen \cup {<<o.track, o.person>>}
       /\ budget_used' = [ budget_used EXCEPT
                              ![o.person] = budget_used[o.person] + 1 ]
       /\ UNCHANGED <<expired, now, membership, round, opened, host_opened, fill,
                       chain, extra_used, resolved_tracks, decision,
                       restore_person, restore_status, restore_at,
                       restore_answer_at, restored_round>>

ClaimFill ==
    LET o == fill
    IN /\ o /= NoOffer
       /\ o.source /= "none"
       /\ o.status = "offered"
       /\ now <= o.claim_by
       /\ membership[o.person] = "active"
       /\ <<o.track, o.person>> \notin seen
       /\ fill' = [ o EXCEPT
                       !.status = "claimed",
                       !.claimed_at = now,
                       !.due =
                           IF o.source = "appoint"
                           THEN o.due
                           ELSE now + FillInEditWindow ]
       /\ seen' = seen \cup {<<o.track, o.person>>}
       /\ regular_seen' =
              (IF o.tier = 2
               THEN regular_seen
               ELSE regular_seen \cup {<<o.track, o.person>>})
       /\ budget_used' =
              (IF o.tier = 2
               THEN budget_used
               ELSE [ budget_used EXCEPT
                          ![o.person] = budget_used[o.person] + 1 ])
       /\ extra_used' =
              (IF o.tier = 2
               THEN extra_used \cup {<<o.round, o.person>>}
               ELSE extra_used)
       /\ chain' =
              (IF chain.has_offer
               THEN [ chain EXCEPT !.status = "filled",
                                     !.has_offer = FALSE ]
               ELSE chain)
       /\ UNCHANGED <<expired, now, membership, round, opened, host_opened, planned,
                       resolved_tracks, decision,
                       restore_person, restore_status, restore_at, restore_answer_at,
                       restored_round>>

SubmitPlanned ==
    LET o == planned
    IN /\ o /= NoOffer
       /\ o.status = "claimed"
       /\ now <= o.due
       /\ planned' = [ o EXCEPT
                          !.status = "submitted",
                          !.ended_at = now ]
       /\ resolved_tracks' = resolved_tracks \cup {o.track}
       /\ UNCHANGED <<expired, now, membership, round, opened, host_opened, fill,
                       chain, seen, regular_seen, extra_used,
                       budget_used, decision,
                       restore_person, restore_status,
                       restore_at, restore_answer_at, restored_round>>

SubmitFill ==
    LET o == fill
    IN /\ o /= NoOffer
       /\ o.status = "claimed"
       /\ now <= o.due
       /\ fill' = [ o EXCEPT
                       !.status = "submitted",
                       !.ended_at = now ]
       /\ resolved_tracks' = resolved_tracks \cup {o.track}
       /\ chain' = IdleChain
       /\ UNCHANGED <<expired, now, membership, round, opened, host_opened, planned,
                       seen, regular_seen, extra_used,
                       budget_used, decision,
                       restore_person, restore_status,
                       restore_at, restore_answer_at, restored_round>>

SkipPlanned ==
    LET o == planned
    IN /\ o /= NoOffer
       /\ o.status \in ActiveStatuses
       /\ planned' = [ o EXCEPT
                          !.status = SkippedStatus(o.status = "claimed"),
                          !.ended_at =
                              IF o.status = "claimed" THEN now ELSE NoTime ]
       /\ chain' = (IF chain.cell = <<round, o.track>>
                    THEN IdleChain ELSE chain)
       /\ UNCHANGED <<expired, now, membership, round, opened, host_opened, fill,
                       seen, regular_seen, extra_used,
                       budget_used, resolved_tracks, decision,
                       restore_person, restore_status, restore_at, restore_answer_at,
                       restored_round>>

SkipFill ==
    LET o == fill
    IN /\ o /= NoOffer
       /\ o.status \in ActiveStatuses
       /\ fill' = [ o EXCEPT
                       !.status = SkippedStatus(o.status = "claimed"),
                       !.ended_at =
                           IF o.status = "claimed" THEN now ELSE NoTime ]
       /\ chain' =
              (IF o.status = "claimed"
               THEN IdleChain
               ELSE (IF chain.has_offer
                     THEN [ chain EXCEPT !.has_offer = FALSE ]
                     ELSE chain))
       /\ UNCHANGED <<expired, now, membership, round, opened, host_opened, planned,
                       seen, regular_seen, extra_used,
                       budget_used, resolved_tracks, decision,
                       restore_person, restore_status, restore_at, restore_answer_at,
                       restored_round>>

ExpirePlanned ==
    LET o == planned
    IN /\ o /= NoOffer
       /\ o.status = "offered"
       /\ now >= o.claim_by
       /\ planned' = [ o EXCEPT !.status = "expired" ]
       /\ expired' = expired \cup {<<o.track, o.person>>}
       /\ chain' = (IF chain.cell = <<round, o.track>>
                    THEN IdleChain ELSE chain)
       /\ UNCHANGED <<now, membership, round, opened, host_opened, fill,
                       seen, regular_seen, extra_used,
                       budget_used, resolved_tracks, decision,
                       restore_person, restore_status, restore_at, restore_answer_at,
                       restored_round>>

ExpireFill ==
    LET o == fill
    IN /\ o /= NoOffer
       /\ o.status = "offered"
       /\ now >= o.claim_by
       /\ fill' = [ o EXCEPT !.status = "expired" ]
       /\ expired' = expired \cup {<<o.track, o.person>>}
       /\ chain' =
              (IF chain.has_offer
               THEN [ chain EXCEPT !.has_offer = FALSE ]
               ELSE chain)
       /\ UNCHANGED <<now, membership, round, opened, host_opened, planned,
                       seen, regular_seen, extra_used,
                       budget_used, resolved_tracks, decision,
                       restore_person, restore_status, restore_at, restore_answer_at,
                       restored_round>>

Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<expired, membership, round, opened, host_opened, planned, fill,
                    chain, seen, regular_seen, extra_used,
                    budget_used, resolved_tracks, decision, restore_person, restore_status,
                    restore_at, restore_answer_at, restored_round>>

\* ---------------------------------------------------------------------------
\* Leave and restore
\* ---------------------------------------------------------------------------

Leave(p) ==
    /\ membership[p] = "active"
    /\ LET planned_active ==
              (planned /= NoOffer
               /\ planned.person = p
               /\ planned.status \in ActiveStatuses)
           fill_active ==
              (fill /= NoOffer
               /\ fill.person = p
               /\ fill.status \in ActiveStatuses)
       IN /\ membership' = [ membership EXCEPT ![p] = "left" ]
          /\ planned' =
               (IF planned_active
                THEN [ planned EXCEPT
                           !.status = SkippedStatus(planned.status = "claimed"),
                           !.ended_at =
                               IF planned.status = "claimed" THEN now ELSE NoTime ]
                ELSE planned)
          /\ fill' =
               (IF fill_active
                THEN [ fill EXCEPT
                           !.status = SkippedStatus(fill.status = "claimed"),
                           !.ended_at =
                               IF fill.status = "claimed" THEN now ELSE NoTime ]
                ELSE fill)
          /\ restore_status' =
               (IF restore_person = p THEN "none" ELSE restore_status)
          /\ chain' =
               (IF fill_active
                THEN (IF fill.status = "claimed"
                      THEN IdleChain
                      ELSE (IF chain.has_offer
                            THEN [ chain EXCEPT !.has_offer = FALSE ]
                            ELSE chain))
                ELSE (IF planned_active
                         /\ chain.cell = <<round, planned.track>>
                      THEN IdleChain
                      ELSE chain))
          /\ UNCHANGED <<expired, now, round, opened, host_opened, seen,
                          regular_seen, extra_used, budget_used, resolved_tracks,
                          decision, restore_person, restore_at,
                          restore_answer_at, restored_round>>

RestoreInvite(p) ==
    /\ membership[p] = "left"
    /\ restore_status \in {"none", "declined", "expired", "restored"}
    /\ restore_person' = p
    /\ restore_status' = "invited"
    /\ restore_at' = now
    /\ restore_answer_at' = NoTime
    /\ UNCHANGED <<expired, now, membership, round, opened, host_opened, planned,
                    fill, chain, seen, regular_seen,
                    extra_used, budget_used, resolved_tracks, decision,
                    restored_round>>

RestoreAccept(p) ==
    /\ restore_person = p
    /\ restore_status = "invited"
    /\ membership[p] = "left"
    /\ now <= restore_at + RestoreWindow
    /\ membership' = [ membership EXCEPT ![p] = "active" ]
    /\ restore_status' = "restored"
    /\ restore_answer_at' = now
    /\ restored_round' = [ restored_round EXCEPT ![p] = round ]
    /\ UNCHANGED <<expired, now, round, opened, host_opened, planned, fill, chain,
                    seen, regular_seen, extra_used, budget_used,
                    resolved_tracks, decision, restore_person, restore_at>>

RestoreDecline(p) ==
    /\ restore_person = p
    /\ restore_status = "invited"
    /\ membership[p] = "left"
    /\ now <= restore_at + RestoreWindow
    /\ restore_status' = "declined"
    /\ restore_answer_at' = now
    /\ UNCHANGED <<expired, now, membership, round, opened, host_opened, planned,
                    fill, chain, seen, regular_seen,
                    extra_used, budget_used, resolved_tracks, decision,
                    restore_person, restore_at, restored_round>>

RestoreExpire(p) ==
    /\ restore_person = p
    /\ restore_status = "invited"
    /\ now > restore_at + RestoreWindow
    /\ restore_status' = "expired"
    /\ restore_answer_at' = now
    /\ UNCHANGED <<expired, now, membership, round, opened, host_opened, planned,
                    fill, chain, seen, regular_seen,
                    extra_used, budget_used, resolved_tracks, decision,
                    restore_person, restore_at, restored_round>>

Next ==
    \/ \E r \in Rounds : HostOpenRound(r)
    \/ OpenHoleCard
    \/ AutoAdvance
    \/ \E cell \in Cells : StartAutoChain(cell)
    \/ \E cell \in Cells : StartHostList(cell)
    \/ AutoOfferTier1
    \/ AutoOfferTier2
    \/ AutoExhaust
    \/ HostListOffer
    \/ HostListExhaust
    \/ \E cell \in Cells, p \in Participants : HostAppoint(cell, p)
    \/ \E cell \in Cells : PassGap(cell)
    \/ ClaimPlanned
    \/ ClaimFill
    \/ SubmitPlanned
    \/ SubmitFill
    \/ SkipPlanned
    \/ SkipFill
    \/ ExpirePlanned
    \/ ExpireFill
    \/ \E p \in Participants : Leave(p)
    \/ \E p \in Participants : RestoreInvite(p)
    \/ \E p \in Participants : RestoreAccept(p)
    \/ \E p \in Participants : RestoreDecline(p)
    \/ \E p \in Participants : RestoreExpire(p)
    \/ Tick

Spec == Init /\ [][Next]_vars /\ WF_vars(Tick)

\* ---------------------------------------------------------------------------
\* Invariants
\* ---------------------------------------------------------------------------

TypeOK ==
    /\ now \in 0..MaxTime
    /\ membership \in [Participants -> {"active", "left"}]
    /\ round \in ({-1} \cup Rounds)
    /\ opened \subseteq Rounds
    /\ host_opened \subseteq Rounds
    /\ OfferOK(planned)
    /\ OfferOK(fill)
    /\ chain.status \in {"idle", "auto", "host_list", "exhausted", "filled"}
    /\ chain.cell \in Cells
    /\ chain.flow \in {"auto", "host_list"}
    /\ chain.offers \in 0..(AutoChainOffers + Len(HostList) + 1)
    /\ chain.tried \subseteq Participants
    /\ chain.first_tier \in {0, 1, 2}
    /\ chain.first_tier1_open \in BOOLEAN
    /\ chain.has_offer \in BOOLEAN
    /\ seen \subseteq Pairs
    /\ regular_seen \subseteq seen
    /\ expired \subseteq Pairs
    /\ extra_used \subseteq Rounds \X Participants
    /\ budget_used \in [Participants -> 0..Cardinality(Pairs)]
    /\ resolved_tracks \subseteq Tracks
    /\ decision \in Cells \cup {NoDecision}
    /\ restore_person \in Participants \cup {NoOne}
    /\ restore_status \in {"none", "invited", "restored", "declined",
                           "expired"}
    /\ restore_at \in 0..MaxTime
    /\ restore_answer_at \in (-1)..MaxTime
    /\ restored_round \in [Participants -> ({-1} \cup Rounds)]

NoRepeat ==
    /\ (planned /= NoOffer /\ planned.status = "offered"
        => <<planned.track, planned.person>> \notin seen)
    /\ (fill /= NoOffer /\ fill.status = "offered"
        => <<fill.track, fill.person>> \notin seen)
    /\ (planned /= NoOffer /\ planned.status \in SeenStatuses
        => <<planned.track, planned.person>> \in seen)
    /\ (fill /= NoOffer /\ fill.status \in SeenStatuses
        => <<fill.track, fill.person>> \in seen)

\* The default ReofferAfterExpiry::Never policy. An expired fill-in pair is
\* never offered again. The other policies (after-cooldown, last-resort, and
\* host-decides) are outside the checked bound.
NoExpiredReoffer ==
    /\ expired \subseteq Pairs
    /\ (fill /= NoOffer /\ fill.status = "offered"
        => <<fill.track, fill.person>> \notin expired)

NoOwnTrack ==
    /\ (planned /= NoOffer => planned.person /= Owner[planned.track])
    /\ (fill /= NoOffer => fill.person /= Owner[fill.track])

\* A hole never consumes the round for the absent person: the pair stays out of
\* the seen ledger, because the person never received the track (D-052).
NoHoleSeen ==
    (planned /= NoOffer /\ planned.status = "skipped_before_claim")
        => <<planned.track, planned.person>> \notin seen

Tier1BeforeTier2 ==
    chain.first_tier = 2 => chain.first_tier1_open = FALSE

\* tier1_open records whether a tier-1 person was eligible when the offer was
\* made. The engine checks the same fact before it offers a tier-2 turn.
Tier2OnlyNoTier1 ==
    fill /= NoOffer /\ fill.tier = 2 => fill.tier1_open = FALSE

OneExtraPerRound ==
    /\ (fill /= NoOffer
        /\ fill.tier = 2
        /\ fill.status = "offered"
        => <<fill.round, fill.person>> \notin extra_used)
    /\ (fill /= NoOffer
        /\ fill.tier = 2
        /\ fill.status \in SeenStatuses
        => <<fill.round, fill.person>> \in extra_used)
    /\ extra_used \subseteq Rounds \X Participants

ExtraTurnOutsideBudget ==
    \A p \in Participants :
        budget_used[p] =
            Cardinality({ pair \in regular_seen : pair[2] = p })

ClaimBeforeEdit ==
    /\ (planned /= NoOffer =>
          /\ planned.source = "planned"
          /\ planned.claim_by = planned.due
          /\ (planned.status \in {"claimed", "submitted", "skipped_after_claim"}
              => planned.claimed_at /= NoTime)
          /\ (planned.claimed_at /= NoTime
              => planned.claimed_at <= planned.claim_by)
          /\ (planned.ended_at /= NoTime
              => planned.claimed_at /= NoTime
                 /\ planned.claimed_at <= planned.ended_at)
          /\ (planned.status = "submitted"
              => planned.ended_at <= planned.due)
          /\ (planned.status \in {"submitted", "skipped_after_claim"}
              => planned.ended_at /= NoTime))
    /\ (fill /= NoOffer =>
          /\ (fill.status \in {"claimed", "submitted", "skipped_after_claim"}
              => fill.claimed_at /= NoTime)
          /\ (fill.claimed_at /= NoTime
              => fill.claimed_at <= fill.claim_by)
          /\ (fill.claimed_at /= NoTime
              => IF fill.source = "appoint"
                 THEN fill.due = fill.claim_by
                 ELSE fill.due = fill.claimed_at + FillInEditWindow)
          /\ (fill.ended_at /= NoTime
              => fill.claimed_at /= NoTime
                 /\ fill.claimed_at <= fill.ended_at)
          /\ (fill.status = "submitted"
              => fill.ended_at <= fill.due)
          /\ (fill.status \in {"submitted", "skipped_after_claim"}
              => fill.ended_at /= NoTime))

SubmitBeforeDue ==
    /\ (planned /= NoOffer /\ planned.status = "submitted"
        => planned.ended_at <= planned.due)
    /\ (fill /= NoOffer /\ fill.status = "submitted"
        => fill.ended_at <= fill.due)

RestoreExpiry ==
    /\ (restore_status = "restored" =>
          /\ restore_at <= restore_answer_at
          /\ restore_answer_at <= restore_at + RestoreWindow)
    /\ (restore_status = "declined" =>
          /\ restore_at <= restore_answer_at
          /\ restore_answer_at <= restore_at + RestoreWindow)
    /\ (restore_status = "expired" =>
          restore_answer_at > restore_at + RestoreWindow)
    /\ (restore_status = "invited" => restore_at <= now)

\* A leaver's future planned turns become gaps because HostOpenRound uses
\* CanPlan, which refuses a left person. No active planned or fill-in offer may
\* point at a leaver. A restored person's planned offers start only after the
\* restore round.
NoFutureAfterLeave ==
    /\ (planned /= NoOffer /\ planned.status \in ActiveStatuses
        => membership[planned.person] = "active")
    /\ (fill /= NoOffer /\ fill.status \in ActiveStatuses
        => membership[fill.person] = "active")
    /\ (planned /= NoOffer
        /\ planned.tier = 0
        /\ planned.status \in ActiveStatuses
        => planned.round > restored_round[planned.person])

NoAutoAdvance ==
    /\ opened = host_opened
    /\ (planned /= NoOffer => planned.round \in opened)
    /\ (fill /= NoOffer => fill.round \in opened)
    /\ (round = -1 => opened = {})
    /\ (round /= -1 => round \in opened)

\* An auto-chain starts only from a stranded assignment. A gap can be
\* host-listed or host-appointed, never auto-chained.
AutoChainFromStranded ==
    chain.status = "auto" /\ chain.offers = 0
    => StrandedAssignment(chain.cell)

\* An exhausted host list has offered or marked every entry that is not
\* eligible now. A tier-2 entry can stay untried while a tier-1 person is
\* eligible.
HostListScanned ==
    chain.status = "exhausted" /\ chain.flow = "host_list" =>
        \A i \in 1..Len(HostList) :
            \/ HostList[i] \in chain.tried
            \/ HostList[i] \in Tier1Candidates(chain.cell, chain.tried)
            \/ HostList[i] \in Tier2Candidates(chain.cell, chain.tried)

ChainBudget ==
    /\ chain.offers <=
         (IF chain.flow = "host_list"
          THEN Len(HostList)
          ELSE AutoChainOffers)
    /\ (chain.status = "exhausted" =>
          decision = (IF StrandedAssignment(chain.cell)
                      THEN chain.cell ELSE NoDecision))
    /\ (chain.has_offer => fill /= NoOffer)
    /\ (decision /= NoDecision => StrandedAssignment(decision))

Inv ==
    /\ TypeOK
    /\ NoRepeat
    /\ NoExpiredReoffer
    /\ NoOwnTrack
    /\ NoHoleSeen
    /\ Tier1BeforeTier2
    /\ Tier2OnlyNoTier1
    /\ OneExtraPerRound
    /\ ExtraTurnOutsideBudget
    /\ ClaimBeforeEdit
    /\ SubmitBeforeDue
    /\ RestoreExpiry
    /\ NoFutureAfterLeave
    /\ NoAutoAdvance
    /\ AutoChainFromStranded
    /\ HostListScanned
    /\ ChainBudget
=============================================================================
