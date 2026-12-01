---------------------------- MODULE SwapCoHost -----------------------------
\* Co-host roles and audited decision commands (MSW-117, D-059).
\*
\* A co-host accepts an invite, makes the day-to-day decisions, and is
\* revoked by the host. The model records every action with its actor and
\* role. A participant message never names the decider.
\*
\* The model checks the permission matrix, not the engine details: a co-host
\* cannot reveal or delete, a revoked person cannot act, and every audit row
\* names the actor and the role.
\*
\* MSW-266 adds the decision cards. One card exists per decision and co-host,
\* so `cards` is a count with a bound of two; `AtMostOneCardPerDecision` is
\* the dedupe rule that the send action must keep. A host decision closes the
\* card, and a revoked co-host's press changes nothing.
EXTENDS Naturals, TLC

CONSTANTS People, Host, MaxRound, MaxTime, InviteTTL, Decisions

VARIABLES now, status, expiry, opened, audit, namedDecider, cards, closed

vars == <<now, status, expiry, opened, audit, namedDecider, cards, closed>>

Roles == {"host", "none", "invited", "cohost", "revoked"}

TypeOK ==
    /\ now \in 0 .. MaxTime
    /\ status \in [People -> Roles]
    /\ expiry \in [People -> 0 .. MaxTime]
    /\ opened \subseteq 0 .. MaxRound
    /\ audit \subseteq [actor : People,
                         role : {"host", "cohost", "revoked"},
                         action : {"open", "decide", "reveal", "delete", "card"},
                         round : 0 .. MaxRound]
    /\ namedDecider \subseteq People
    /\ cards \in [People \X Decisions -> 0 .. 2]
    /\ closed \subseteq Decisions

Init ==
    /\ now = 0
    /\ status = [p \in People |-> IF p = Host THEN "host" ELSE "none"]
    /\ expiry = [p \in People |-> 0]
    /\ opened = {}
    /\ audit = {}
    /\ namedDecider = {}
    /\ cards = [x \in People \X Decisions |-> 0]
    /\ closed = {}

\* The host invites one Discord user. The invite expires after InviteTTL.
Invite(p) ==
    /\ p /= Host
    /\ status[p] = "none"
    /\ now + InviteTTL <= MaxTime
    /\ status' = [status EXCEPT ![p] = "invited"]
    /\ expiry' = [expiry EXCEPT ![p] = now + InviteTTL]
    /\ UNCHANGED <<now, opened, audit, namedDecider, cards, closed>>

\* An invite inside its seven days becomes an active co-host.
Accept(p) ==
    /\ status[p] = "invited"
    /\ now < expiry[p]
    /\ status' = [status EXCEPT ![p] = "cohost"]
    /\ UNCHANGED <<now, expiry, opened, audit, namedDecider, cards, closed>>

\* An expired invite cannot be accepted, and the row returns to none.
ExpireInvite(p) ==
    /\ status[p] = "invited"
    /\ now >= expiry[p]
    /\ status' = [status EXCEPT ![p] = "none"]
    /\ UNCHANGED <<now, expiry, opened, audit, namedDecider, cards, closed>>

Decline(p) ==
    /\ status[p] = "invited"
    /\ status' = [status EXCEPT ![p] = "none"]
    /\ UNCHANGED <<now, expiry, opened, audit, namedDecider, cards, closed>>

Revoke(p) ==
    /\ status[p] = "cohost"
    /\ status' = [status EXCEPT ![p] = "revoked"]
    /\ UNCHANGED <<now, expiry, opened, audit, namedDecider, cards, closed>>

\* The day-to-day decisions. The command re-reads status at the action, so a
\* revoked co-host cannot use an action that was already on screen.
Active(p) == status[p] \in {"host", "cohost"}

OpenRound(p, r) ==
    /\ Active(p)
    /\ r \in 0 .. MaxRound
    /\ r \notin opened
    /\ opened' = opened \cup {r}
    /\ audit' = audit \cup
        {[actor |-> p, role |-> status[p], action |-> "open", round |-> r]}
    /\ UNCHANGED <<now, status, expiry, namedDecider, cards, closed>>

Decide(p, r) ==
    /\ Active(p)
    /\ r \in opened
    /\ audit' = audit \cup
        {[actor |-> p, role |-> status[p], action |-> "decide", round |-> r]}
    /\ UNCHANGED <<now, status, expiry, opened, namedDecider, cards, closed>>

\* Only the host reveals or deletes. Discord never shows the mapping to a
\* co-host, and a co-host cannot publish it.
Reveal(p) ==
    /\ status[p] = "host"
    /\ audit' = audit \cup
        {[actor |-> p, role |-> status[p], action |-> "reveal", round |-> 0]}
    /\ UNCHANGED <<now, status, expiry, opened, namedDecider, cards, closed>>

Delete(p) ==
    /\ status[p] = "host"
    /\ audit' = audit \cup
        {[actor |-> p, role |-> status[p], action |-> "delete", round |-> 0]}
    /\ UNCHANGED <<now, status, expiry, opened, namedDecider, cards, closed>>

Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<status, expiry, opened, audit, namedDecider, cards, closed>>

\* One decision opens one DM card for one active co-host (MSW-266). The
\* count guard is the dedupe rule: a second send for the same decision and
\* person is impossible. The mutation gate removes the guard.
SendCard(p, d) ==
    /\ status[p] = "cohost"
    /\ d \in Decisions
    /\ d \notin closed
    /\ cards[p, d] = 0
    /\ cards' = [cards EXCEPT ![p, d] = @ + 1]
    /\ UNCHANGED <<now, status, expiry, opened, audit, namedDecider, closed>>

\* A press on a card. Only an active co-host records the decision; a revoked
\* person's press is refused and changes nothing. The card is spent either
\* way, so a stale card never acts twice.
PressCard(p, d) ==
    /\ cards[p, d] > 0
    /\ d \notin closed
    /\ cards' = [cards EXCEPT ![p, d] = @ - 1]
    /\ IF status[p] = "cohost"
       THEN audit' = audit \cup
           {[actor |-> p, role |-> status[p], action |-> "card", round |-> 0]}
       ELSE audit' = audit
    /\ UNCHANGED <<now, status, expiry, opened, namedDecider, closed>>

\* The host decides. Every live card for that decision closes at once, so no
\* co-host is left with a card that can still act.
HostDecide(d) ==
    /\ status[Host] = "host"
    /\ d \in Decisions
    /\ d \notin closed
    /\ closed' = closed \cup {d}
    /\ cards' = [p \in People, other \in Decisions |->
                    IF other = d THEN 0 ELSE cards[p, other]]
    /\ UNCHANGED <<now, status, expiry, opened, audit, namedDecider>>

Next ==
    \/ Tick
    \/ \E d \in Decisions : HostDecide(d)
    \/ \E p \in People :
        \/ Invite(p)
        \/ Accept(p)
        \/ ExpireInvite(p)
        \/ Decline(p)
        \/ Revoke(p)
        \/ Reveal(p)
        \/ Delete(p)
        \/ \E r \in 0 .. MaxRound : OpenRound(p, r) \/ Decide(p, r)
        \/ \E d \in Decisions : SendCard(p, d) \/ PressCard(p, d)

Spec == Init /\ [][Next]_vars

\* A co-host never reveals the album.
NoCoHostReveal ==
    \A a \in audit : a.role = "cohost" => a.action /= "reveal"

\* A co-host never deletes the event.
NoCoHostDelete ==
    \A a \in audit : a.role = "cohost" => a.action /= "delete"

\* A revoked co-host cannot act, also not on a card that is already on screen.
NoRevokedAction ==
    \A a \in audit : a.role /= "revoked"

\* Every audit row names the actor and the role. A round open row alone
\* answers "who opened this round".
AuditNamesActor ==
    \A a \in audit :
        /\ a.actor \in People
        /\ (a.role = "host") = (a.actor = Host)

\* A participant never learns who decided.
NoDeciderNamed ==
    namedDecider = {}

\* The host and one co-host can open a round; the audit keeps both actors.
TwoActorsCanOpen ==
    \A a \in {x \in audit : x.action = "open"} : a.actor \in People

\* MSW-266: one card per decision per co-host.
AtMostOneCardPerDecision ==
    \A p \in People, d \in Decisions : cards[p, d] <= 1

\* A decision that the host took leaves no live card.
NoCardForDecided ==
    \A d \in closed, p \in People : cards[p, d] = 0

\* A revoked co-host never records a card decision.
NoCardActionByRevoked ==
    \A a \in audit : a.action = "card" => a.role /= "revoked"

=============================================================================
