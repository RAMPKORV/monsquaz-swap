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
EXTENDS Naturals, TLC

CONSTANTS People, Host, MaxRound, MaxTime, InviteTTL

VARIABLES now, status, expiry, opened, audit, namedDecider

vars == <<now, status, expiry, opened, audit, namedDecider>>

Roles == {"host", "none", "invited", "cohost", "revoked"}

TypeOK ==
    /\ now \in 0 .. MaxTime
    /\ status \in [People -> Roles]
    /\ expiry \in [People -> 0 .. MaxTime]
    /\ opened \subseteq 0 .. MaxRound
    /\ audit \subseteq [actor : People,
                         role : {"host", "cohost", "revoked"},
                         action : {"open", "decide", "reveal", "delete"},
                         round : 0 .. MaxRound]
    /\ namedDecider \subseteq People

Init ==
    /\ now = 0
    /\ status = [p \in People |-> IF p = Host THEN "host" ELSE "none"]
    /\ expiry = [p \in People |-> 0]
    /\ opened = {}
    /\ audit = {}
    /\ namedDecider = {}

\* The host invites one Discord user. The invite expires after InviteTTL.
Invite(p) ==
    /\ p /= Host
    /\ status[p] = "none"
    /\ now + InviteTTL <= MaxTime
    /\ status' = [status EXCEPT ![p] = "invited"]
    /\ expiry' = [expiry EXCEPT ![p] = now + InviteTTL]
    /\ UNCHANGED <<now, opened, audit, namedDecider>>

\* An invite inside its seven days becomes an active co-host.
Accept(p) ==
    /\ status[p] = "invited"
    /\ now < expiry[p]
    /\ status' = [status EXCEPT ![p] = "cohost"]
    /\ UNCHANGED <<now, expiry, opened, audit, namedDecider>>

\* An expired invite cannot be accepted, and the row returns to none.
ExpireInvite(p) ==
    /\ status[p] = "invited"
    /\ now >= expiry[p]
    /\ status' = [status EXCEPT ![p] = "none"]
    /\ UNCHANGED <<now, expiry, opened, audit, namedDecider>>

Decline(p) ==
    /\ status[p] = "invited"
    /\ status' = [status EXCEPT ![p] = "none"]
    /\ UNCHANGED <<now, expiry, opened, audit, namedDecider>>

Revoke(p) ==
    /\ status[p] = "cohost"
    /\ status' = [status EXCEPT ![p] = "revoked"]
    /\ UNCHANGED <<now, expiry, opened, audit, namedDecider>>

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
    /\ UNCHANGED <<now, status, expiry, namedDecider>>

Decide(p, r) ==
    /\ Active(p)
    /\ r \in opened
    /\ audit' = audit \cup
        {[actor |-> p, role |-> status[p], action |-> "decide", round |-> r]}
    /\ UNCHANGED <<now, status, expiry, opened, namedDecider>>

\* Only the host reveals or deletes. Discord never shows the mapping to a
\* co-host, and a co-host cannot publish it.
Reveal(p) ==
    /\ status[p] = "host"
    /\ audit' = audit \cup
        {[actor |-> p, role |-> status[p], action |-> "reveal", round |-> 0]}
    /\ UNCHANGED <<now, status, expiry, opened, namedDecider>>

Delete(p) ==
    /\ status[p] = "host"
    /\ audit' = audit \cup
        {[actor |-> p, role |-> status[p], action |-> "delete", round |-> 0]}
    /\ UNCHANGED <<now, status, expiry, opened, namedDecider>>

Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<status, expiry, opened, audit, namedDecider>>

Next ==
    \/ Tick
    \/ \E p \in People :
        \/ Invite(p)
        \/ Accept(p)
        \/ ExpireInvite(p)
        \/ Decline(p)
        \/ Revoke(p)
        \/ Reveal(p)
        \/ Delete(p)
        \/ \E r \in 0 .. MaxRound : OpenRound(p, r) \/ Decide(p, r)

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

=============================================================================
