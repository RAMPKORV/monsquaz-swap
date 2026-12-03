---------------------------- MODULE SwapGuidance ----------------------------
\* Design model for the owner rule in MSW-176: people must always understand
\* what they can do and what is expected from them.
\*
\* The model follows the classic flow for participants and the host:
\* join and seed, roster lock, round offers, claim, edit, the deadline prompt,
\* skips, leave, the restore invitation, fill-in decisions, and the reveal.
\* Each transition records the last message that a participant got (`told`).
\* `Catalog` is the copy catalog: for each message, the task that it names
\* and the actions that it offers. The host side uses the decision queue and
\* the next-action card of mission control (`HostNext`).
\*
\* The properties:
\* - TaskAnnounced: the last message names the task the state expects.
\* - NoDeadEnd: that message offers an action that resolves the task, and
\*   the engine accepts the action in the current state.
\* - HostTaskAnnounced: every open host decision sent a host alert, and the
\*   next-action card names the expected host task.
\* - HostNoDeadEnd: every decision card and the next-action card offer an
\*   action that resolves the task and that the engine accepts.
\* - RefusalAlerted: every open seed refusal sent a host alert (MSW-258).
\* - RefusalCleared: a seed refusal alert exists only while the person still
\*   waits for a seed. The accepted seed clears it.
\*
\* Outside the model: the queue, pause and resume, quiet hours, the
\* reminder percentages, the claim cap, groups, the outbox (SwapDelivery owns
\* delivery), real time, and the message text. A stale button on an old
\* message is outside the model; the engine answers it with an ephemeral
\* reply.
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS People, Rounds

ASSUME People # {}
ASSUME Rounds \in Nat \ {0}

VARIABLES ev, round, st, told, fillins, decisions, alerted, seeds, mapped,
          refusals, refusalAlerts

vars == <<ev, round, st, told, fillins, decisions, alerted, seeds, mapped,
          refusals, refusalAlerts>>

Events == {"signup", "review", "active", "revealed"}
States == {"joined", "seeded", "fillin", "waiting", "offered", "claimed",
           "overdue", "done", "left", "invited"}
Kinds == {"overdue", "fill"}
Decisions == [kind : Kinds, who : People]
\* The open seed refusals, one element per person. The engine key adds the
\* track and the reason; a join has no track yet, and a repeated reason adds
\* no element, so a retry storm keeps one alert (MSW-258).
Refusals == People

\* The participant copy catalog. Each entry mirrors the message that the
\* engine sends today. `none` means the message expects nothing. For an entry
\* with a task, `says` is a literal part of the real text in the file `src`,
\* and `via` names the PendingDelivery variant that carries it ("Direct" is a
\* direct send_dm without buttons). scripts/tests/guidance-catalog.test.mjs
\* checks the text, the buttons, and the text actions against the code.
Catalog ==
    [ join       |-> [task |-> "seed", actions |-> {"send_file"}, via |-> "Direct", src |-> "crates/swap-engine/src/inbound.rs", says |-> "Send one track file in this DM"],
      seed_ack   |-> [task |-> "none", actions |-> {}],
      seed_refused |-> [task |-> "seed", actions |-> {"send_file"}, via |-> "Direct", src |-> "crates/swap-engine/src/copy.rs", says |-> "Send a smaller file, or ask the host to raise the limit."],
      fillin     |-> [task |-> "none", actions |-> {}],
      locked     |-> [task |-> "none", actions |-> {}],
      offer      |-> [task |-> "answer_offer", actions |-> {"claim", "skip", "offer_help", "leave"}, via |-> "Offer", src |-> "crates/swap-engine/src/delivery.rs", says |-> "A track for you."],
      pack       |-> [task |-> "seed", actions |-> {"send_file", "leave"}, via |-> "Pack", src |-> "crates/swap-engine/src/engine/setup.rs", says |-> "Send the file here"],
      track_file |-> [task |-> "edit", actions |-> {"send_file", "leave"}, via |-> "File", src |-> "crates/swap-engine/src/delivery.rs", says |-> "Edit the file and send it back here by"],
      overdue    |-> [task |-> "edit", actions |-> {"send_file", "extend", "leave"}, via |-> "ActionPrompt", src |-> "crates/swap-engine/src/engine/deadlines.rs", says |-> "Send your file here to finish, or press Extend for more time."],
      extended   |-> [task |-> "edit", actions |-> {"send_file"}, via |-> "Dm", src |-> "crates/swap-engine/src/engine/deadlines.rs", says |-> "Send the edited file here before then."],
      submitted  |-> [task |-> "none", actions |-> {}],
      skipped    |-> [task |-> "none", actions |-> {}],
      missed     |-> [task |-> "none", actions |-> {}],
      left       |-> [task |-> "none", actions |-> {}],
      restore    |-> [task |-> "answer_restore", actions |-> {"restore_ok", "restore_no"}, via |-> "Restore", src |-> "crates/swap-engine/src/delivery.rs", says |-> "Press Confirm to take planned turns again. Press Decline to stay out."],
      restored   |-> [task |-> "none", actions |-> {}] ]

Messages == DOMAIN Catalog

\* The actions that resolve each task. Leave ends the task but is an exit,
\* not an answer, so it does not count.
Resolves ==
    [ seed           |-> {"send_file"},
      answer_offer   |-> {"claim", "skip"},
      edit           |-> {"send_file", "skip"},
      answer_restore |-> {"restore_ok", "restore_no"} ]

\* The task that the state expects from a participant.
Task(p) ==
    CASE st[p] = "joined" /\ ev = "signup" -> "seed"
      [] st[p] = "offered" -> "answer_offer"
      [] st[p] \in {"claimed", "overdue"} -> "edit"
      [] st[p] = "invited" -> "answer_restore"
      [] OTHER -> "none"

\* The engine guard for each participant action.
Enabled(p, a) ==
    CASE a = "send_file" ->
            \/ (ev = "signup" /\ st[p] = "joined")
            \/ st[p] \in {"claimed", "overdue"}
      [] a \in {"claim"} -> st[p] = "offered" /\ ev = "active"
      [] a = "skip" -> st[p] \in {"offered", "claimed", "overdue"}
      [] a = "extend" -> st[p] \in {"claimed", "overdue"}
      [] a \in {"restore_ok", "restore_no"} -> st[p] = "invited"
      [] a = "leave" -> st[p] \notin {"left", "invited"}
      [] OTHER -> FALSE

NoActive == \A p \in People : st[p] \notin {"offered", "claimed", "overdue"}

\* A person who can take a fill-in turn for the track of `who`.
FillCandidates(who) ==
    {q \in People : q /= who /\ st[q] \in {"fillin", "waiting", "done"}}

\* Every open decision is a fill-in for a turn that no person can take. Such a
\* turn is stranded: opening the next round passes it unchanged, so the next
\* step is still the next round (MSW-253).
StrandedOnly == \A d \in decisions : d.kind = "fill" /\ FillCandidates(d.who) = {}

\* The expected host task outside the decision queue. A decision with a
\* candidate, or an overdue holder, is the card's task, not the next round's.
PhaseTask ==
    CASE ev = "signup" /\ seeds > 0 -> "lock_roster"
      [] ev = "review" -> "start"
      [] ev = "active" /\ NoActive /\ round < Rounds /\ StrandedOnly -> "open_round"
      [] ev = "active" /\ NoActive /\ round = Rounds /\ StrandedOnly -> "reveal"
      [] OTHER -> "none"

\* The views of mission control: the calm line (quietLine in phase.ts) or
\* the next-action detail (host_mission_control), and the primary action.
\* `says` is a literal part of the real text in `src`. A text with "Nothing
\* needs you" announces no task; guidance-catalog.test.mjs checks that rule.
HostViews ==
    [ lock       |-> [task |-> "lock_roster", actions |-> {"lock_roster"}, src |-> "src-tauri/src/host/mission.rs", says |-> "Close joining locks the participants. Then build the schedule."],
      wait_seeds |-> [task |-> "none", actions |-> {}, src |-> "ui/src/views/mission/phase.ts", says |-> "Nothing needs you. Round 1 is open."],
      start      |-> [task |-> "start", actions |-> {"start_event"}, src |-> "ui/src/views/mission/phase.ts", says |-> "is complete. Open "],
      open_round |-> [task |-> "open_round", actions |-> {"open_round", "pass"}, src |-> "ui/src/views/mission/phase.ts", says |-> "is ready. Open it when you are."],
      open_empty |-> [task |-> "open_round", actions |-> {"open_round", "pass"}, src |-> "ui/src/views/mission/phase.ts", says |-> "will stay empty."],
      reveal_map |-> [task |-> "reveal", actions |-> {"map_channel"}, src |-> "src-tauri/src/host/reveal.rs", says |-> "Map the reveal channel before you reveal the event."],
      reveal     |-> [task |-> "reveal", actions |-> {"reveal"}, src |-> "ui/src/views/mission/phase.ts", says |-> "Every round is complete. Reveal the event when you are."],
      working    |-> [task |-> "none", actions |-> {}, src |-> "ui/src/views/mission/phase.ts", says |-> "Nothing needs you."] ]

\* The view that mission control shows (event_phase and next_action).
HostNext ==
    CASE ev = "signup" /\ seeds > 0 -> HostViews.lock
      [] ev = "signup" -> HostViews.wait_seeds
      [] ev = "review" -> HostViews.start
      [] ev = "active" /\ NoActive /\ round < Rounds /\ StrandedOnly /\ decisions /= {} -> HostViews.open_empty
      [] ev = "active" /\ NoActive /\ round < Rounds /\ StrandedOnly -> HostViews.open_round
      [] ev = "active" /\ NoActive /\ round = Rounds /\ ~mapped -> HostViews.reveal_map
      [] ev = "active" /\ NoActive /\ round = Rounds -> HostViews.reveal
      [] OTHER -> HostViews.working

HostResolves ==
    [ lock_roster |-> {"lock_roster"},
      start       |-> {"start_event"},
      open_round  |-> {"open_round", "pass"},
      reveal      |-> {"reveal", "map_channel"} ]

\* The actions on each decision card in the queue.
CardActions ==
    [ overdue |-> {"extend", "mark_missed"},
      fill    |-> {"assign_fill", "pass"} ]

HostEnabled(a, d) ==
    CASE a = "lock_roster" -> ev = "signup" /\ seeds > 0
      [] a = "start_event" -> ev = "review"
      [] a = "open_round" -> ev = "active" /\ NoActive /\ round < Rounds /\ StrandedOnly
      [] a = "map_channel" -> ~mapped
      [] a = "reveal" -> ev = "active" /\ NoActive /\ round = Rounds /\ mapped /\ StrandedOnly
      [] a \in {"extend", "mark_missed"} -> d \in decisions /\ st[d.who] = "overdue"
      [] a = "assign_fill" -> d \in decisions /\ FillCandidates(d.who) /= {}
      [] a = "pass" -> d \in decisions
      [] OTHER -> FALSE

NoDecision == [kind |-> "fill", who |-> CHOOSE p \in People : TRUE]

Init ==
    /\ ev = "signup"
    /\ round = 0
    /\ st = [p \in People |-> "joined"]
    /\ told = [p \in People |-> "join"]
    /\ fillins = {}
    /\ decisions = {}
    /\ alerted = {}
    /\ seeds = 0
    /\ mapped = FALSE
    /\ refusals = {}
    /\ refusalAlerts = {}

\* Open a host decision and alert the host in the same step.
Open(d) ==
    /\ decisions' = decisions \cup {d}
    /\ alerted' = alerted \cup {d}

\* A turn that ends before its submit strands the track.
Strand(p) == Open([kind |-> "fill", who |-> p])

Overdue(p) == [kind |-> "overdue", who |-> p]

---------------------------------------------------------------------------
\* Participant actions.

SendSeed(p) ==
    /\ ev = "signup"
    /\ st[p] = "joined"
    /\ st' = [st EXCEPT ![p] = "seeded"]
    /\ told' = [told EXCEPT ![p] = "seed_ack"]
    /\ seeds' = seeds + 1
    \* The accepted seed clears every refusal alert for the person.
    /\ refusals' = refusals \ {p}
    /\ UNCHANGED <<ev, round, fillins, decisions, alerted, mapped, refusalAlerts>>

\* A refused seed keeps the person in the seed task and opens one host alert
\* per person. The engine key adds the track and the reason; an element that
\* already exists is not added again, so a retry storm keeps one alert
\* (MSW-200, MSW-258).
Refuse(p) ==
    /\ ev = "signup"
    /\ st[p] = "joined"
    /\ told' = [told EXCEPT ![p] = "seed_refused"]
    /\ refusals' = refusals \cup {p}
    /\ refusalAlerts' = refusalAlerts \cup {p}
    /\ UNCHANGED <<ev, round, st, fillins, decisions, alerted, seeds, mapped>>

Claim(p) ==
    /\ ev = "active"
    /\ st[p] = "offered"
    /\ st' = [st EXCEPT ![p] = "claimed"]
    /\ told' = [told EXCEPT ![p] = "track_file"]
    /\ UNCHANGED <<ev, round, fillins, decisions, alerted, seeds, mapped, refusals, refusalAlerts>>

SkipOffer(p) ==
    /\ st[p] = "offered"
    /\ st' = [st EXCEPT ![p] = "done"]
    /\ told' = [told EXCEPT ![p] = "skipped"]
    /\ Strand(p)
    /\ UNCHANGED <<ev, round, fillins, seeds, mapped, refusals, refusalAlerts>>

SkipClaimed(p) ==
    /\ st[p] \in {"claimed", "overdue"}
    /\ st' = [st EXCEPT ![p] = "done"]
    /\ told' = [told EXCEPT ![p] = "skipped"]
    /\ decisions' = (decisions \ {Overdue(p)}) \cup {[kind |-> "fill", who |-> p]}
    /\ alerted' = alerted \cup {[kind |-> "fill", who |-> p]}
    /\ UNCHANGED <<ev, round, fillins, seeds, mapped, refusals, refusalAlerts>>

\* A late file still counts while the overdue decision is open.
Submit(p) ==
    /\ st[p] \in {"claimed", "overdue"}
    /\ st' = [st EXCEPT ![p] = "done"]
    /\ told' = [told EXCEPT ![p] = "submitted"]
    /\ decisions' = decisions \ {Overdue(p)}
    /\ UNCHANGED <<ev, round, fillins, alerted, seeds, mapped, refusals, refusalAlerts>>

\* The first extension request is approved at once.
AskExtend(p) ==
    /\ st[p] \in {"claimed", "overdue"}
    /\ st' = [st EXCEPT ![p] = "claimed"]
    /\ told' = [told EXCEPT ![p] = "extended"]
    /\ decisions' = decisions \ {Overdue(p)}
    /\ UNCHANGED <<ev, round, fillins, alerted, seeds, mapped, refusals, refusalAlerts>>

Leave(p) ==
    /\ st[p] \notin {"left", "invited"}
    /\ st' = [st EXCEPT ![p] = "left"]
    /\ told' = [told EXCEPT ![p] = "left"]
    /\ IF st[p] \in {"offered", "claimed", "overdue"}
       THEN /\ decisions' = (decisions \ {Overdue(p)}) \cup {[kind |-> "fill", who |-> p]}
            /\ alerted' = alerted \cup {[kind |-> "fill", who |-> p]}
       ELSE UNCHANGED <<decisions, alerted>>
    \* A person who leaves takes their refusal alert with them.
    /\ refusals' = refusals \ {p}
    /\ UNCHANGED <<ev, round, fillins, seeds, mapped, refusalAlerts>>

AnswerRestore(p, accept) ==
    /\ st[p] = "invited"
    /\ ev /= "revealed"
    /\ st' = [st EXCEPT ![p] = IF accept THEN "waiting" ELSE "left"]
    \* A decline sends nothing more (D-051).
    /\ told' = IF accept THEN [told EXCEPT ![p] = "restored"] ELSE told
    /\ UNCHANGED <<ev, round, fillins, decisions, alerted, seeds, mapped, refusals, refusalAlerts>>

---------------------------------------------------------------------------
\* Engine actions on a deadline.

Deadline(p) ==
    /\ ev = "active"
    /\ st[p] = "claimed"
    /\ st' = [st EXCEPT ![p] = "overdue"]
    /\ told' = [told EXCEPT ![p] = "overdue"]
    /\ Open(Overdue(p))
    /\ UNCHANGED <<ev, round, fillins, seeds, mapped, refusals, refusalAlerts>>

\* The round deadline passes on an unclaimed offer. No DM is sent.
ExpireOffer(p) ==
    /\ ev = "active"
    /\ st[p] = "offered"
    /\ st' = [st EXCEPT ![p] = "done"]
    /\ Strand(p)
    /\ UNCHANGED <<ev, round, told, fillins, seeds, mapped, refusals, refusalAlerts>>

\* The 7-day restore window ends. The engine sends no DM.
RestoreExpire(p) ==
    /\ st[p] = "invited"
    /\ st' = [st EXCEPT ![p] = "left"]
    /\ UNCHANGED <<ev, round, told, fillins, decisions, alerted, seeds, mapped, refusals, refusalAlerts>>

---------------------------------------------------------------------------
\* Host actions.

LockRoster ==
    /\ HostEnabled("lock_roster", NoDecision)
    /\ ev' = "review"
    /\ fillins' = {p \in People : st[p] = "joined"}
    /\ st' = [p \in People |->
                CASE st[p] = "joined" -> "fillin"
                  [] st[p] = "seeded" -> "waiting"
                  [] OTHER -> st[p]]
    /\ told' = [p \in People |->
                CASE st[p] = "joined" -> "fillin"
                  [] st[p] = "seeded" -> "locked"
                  [] OTHER -> told[p]]
    \* The roster lock closes seed intake, so no refusal alert survives it.
    /\ refusals' = {}
    /\ UNCHANGED <<round, decisions, alerted, seeds, mapped, refusalAlerts>>

\* Open the next round: every active participant gets an offer. A stranded
\* fill-in decision (no candidate) closes, and its track passes unchanged
\* (MSW-253). Open fill-in decisions with a candidate block the open.
OpenOffers ==
    /\ st' = [p \in People |->
                IF p \notin fillins /\ st[p] \in {"waiting", "done"}
                THEN "offered"
                ELSE IF st[p] = "done" THEN "fillin" ELSE st[p]]
    /\ told' = [p \in People |->
                IF p \notin fillins /\ st[p] \in {"waiting", "done"}
                THEN "offer" ELSE told[p]]
    /\ decisions' = {d \in decisions : d.kind /= "fill"}
    /\ UNCHANGED <<fillins, alerted, seeds, mapped, refusals, refusalAlerts>>

StartEvent ==
    /\ HostEnabled("start_event", NoDecision)
    /\ ev' = "active"
    /\ round' = 1
    /\ OpenOffers

OpenRound ==
    /\ HostEnabled("open_round", NoDecision)
    /\ round' = round + 1
    /\ OpenOffers
    /\ UNCHANGED ev

AssignFill(d, q) ==
    /\ HostEnabled("assign_fill", d)
    /\ d.kind = "fill"
    /\ q \in FillCandidates(d.who)
    /\ st' = [st EXCEPT ![q] = "offered"]
    /\ told' = [told EXCEPT ![q] = "offer"]
    /\ decisions' = decisions \ {d}
    /\ UNCHANGED <<ev, round, fillins, alerted, seeds, mapped, refusals, refusalAlerts>>

Pass(d) ==
    /\ HostEnabled("pass", d)
    /\ d.kind = "fill"
    /\ decisions' = decisions \ {d}
    /\ UNCHANGED <<ev, round, st, told, fillins, alerted, seeds, mapped, refusals, refusalAlerts>>

HostExtend(d) ==
    /\ HostEnabled("extend", d)
    /\ d.kind = "overdue"
    /\ st' = [st EXCEPT ![d.who] = "claimed"]
    /\ told' = [told EXCEPT ![d.who] = "extended"]
    /\ decisions' = decisions \ {d}
    /\ UNCHANGED <<ev, round, fillins, alerted, seeds, mapped, refusals, refusalAlerts>>

MarkMissed(d) ==
    /\ HostEnabled("mark_missed", d)
    /\ d.kind = "overdue"
    /\ st' = [st EXCEPT ![d.who] = "done"]
    /\ told' = [told EXCEPT ![d.who] = "missed"]
    /\ decisions' = (decisions \ {d}) \cup {[kind |-> "fill", who |-> d.who]}
    /\ alerted' = alerted \cup {[kind |-> "fill", who |-> d.who]}
    /\ UNCHANGED <<ev, round, fillins, seeds, mapped, refusals, refusalAlerts>>

InviteBack(p) ==
    /\ ev \in {"signup", "review", "active"}
    /\ st[p] = "left"
    /\ st' = [st EXCEPT ![p] = "invited"]
    /\ told' = [told EXCEPT ![p] = "restore"]
    /\ UNCHANGED <<ev, round, fillins, decisions, alerted, seeds, mapped, refusals, refusalAlerts>>

MapChannel ==
    /\ HostEnabled("map_channel", NoDecision)
    /\ mapped' = TRUE
    /\ UNCHANGED <<ev, round, st, told, fillins, decisions, alerted, seeds, refusals, refusalAlerts>>

Reveal ==
    /\ HostEnabled("reveal", NoDecision)
    /\ ev' = "revealed"
    /\ decisions' = {}
    /\ refusals' = {}
    /\ UNCHANGED <<round, st, told, fillins, alerted, seeds, mapped, refusalAlerts>>

Next ==
    \/ \E p \in People :
        \/ SendSeed(p) \/ Claim(p) \/ SkipOffer(p) \/ SkipClaimed(p)
        \/ Submit(p) \/ AskExtend(p) \/ Leave(p)
        \/ AnswerRestore(p, TRUE) \/ AnswerRestore(p, FALSE)
        \/ Deadline(p) \/ ExpireOffer(p) \/ RestoreExpire(p) \/ InviteBack(p)
        \/ Refuse(p)
    \/ \E d \in decisions :
        \/ Pass(d) \/ HostExtend(d) \/ MarkMissed(d)
        \/ \E q \in People : AssignFill(d, q)
    \/ LockRoster \/ StartEvent \/ OpenRound \/ MapChannel \/ Reveal

Spec == Init /\ [][Next]_vars

---------------------------------------------------------------------------
\* Properties.

TypeOK ==
    /\ ev \in Events
    /\ round \in 0 .. Rounds
    /\ st \in [People -> States]
    /\ told \in [People -> Messages]
    /\ fillins \subseteq People
    /\ decisions \subseteq Decisions
    /\ alerted \subseteq Decisions
    /\ seeds \in 0 .. Cardinality(People)
    /\ mapped \in BOOLEAN
    /\ refusals \subseteq Refusals
    /\ refusalAlerts \subseteq Refusals

TaskAnnounced ==
    \A p \in People :
        Task(p) /= "none" => Catalog[told[p]].task = Task(p)

NoDeadEnd ==
    \A p \in People :
        Task(p) /= "none" =>
            \E a \in Catalog[told[p]].actions :
                a \in Resolves[Task(p)] /\ Enabled(p, a)

HostTaskAnnounced ==
    /\ decisions \subseteq alerted
    /\ PhaseTask /= "none" => HostNext.task = PhaseTask

HostNoDeadEnd ==
    /\ \A d \in decisions :
        \E a \in CardActions[d.kind] : HostEnabled(a, d)
    /\ PhaseTask /= "none" =>
        \/ \E a \in HostNext.actions :
            a \in HostResolves[PhaseTask] /\ HostEnabled(a, NoDecision)
        \/ \E d \in decisions : \E a \in HostNext.actions :
            a \in HostResolves[PhaseTask] /\ HostEnabled(a, d)

\* MSW-258: every open seed refusal raised a host alert, and that alert
\* exists only while the person still waits for a seed.
RefusalAlerted == refusals \subseteq refusalAlerts

RefusalCleared == \A p \in refusals : st[p] = "joined"

\* Reachability witnesses. scripts/formal/check.sh requires TLC to report
\* each one as violated, so the properties above are not vacuous.
NeverOverdue == \A p \in People : st[p] /= "overdue"
NeverInvited == \A p \in People : st[p] /= "invited"
NeverFillDecision == \A d \in decisions : d.kind /= "fill"
NeverRevealTask == PhaseTask /= "reveal"
NeverRefusal == refusals = {}
NeverRevealed == ev /= "revealed"
NeverStrandedOpen == decisions = {} \/ ~StrandedOnly
=============================================================================
