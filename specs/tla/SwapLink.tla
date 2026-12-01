----------------------------- MODULE SwapLink -------------------------------
\* D-058 / MSW-116: the host remove and the alt-account link.
\*
\* One person can hold two Discord accounts. The host links the second account
\* to the participant. The link merges two sets for every later offer:
\*
\*   seen   the receipt of the account that received the track. The receipt
\*          is written at the claim, so `seen` holds no offer.
\*   linked the accounts of one person. `Group(p)` is the person.
\*
\* The link copies no row. `seen` stays per account and every offer reads the
\* union over Group, so an unlink restores the previous behaviour without an
\* undo step. The ghost variable `touched` records what a real receipt wrote;
\* `SeenOnlyByTouch` holds it equal to `seen`, so a link or a removal that
\* writes the ledger is caught.
\*
\* A removal is the host leave without consent: the person leaves the roster,
\* a held or offered turn is revoked, and no seen row is written. The round
\* and the hole rules stay in SwapFillIn and SwapHole.
\*
\* D-110 / MSW-304: a block keeps a person out. `blocked` holds the accounts
\* with a block row that covers this event; a block for every event and a
\* block for this event read the same here. A block covers the whole group:
\* `IsBlocked(a)` is true when any account of the person is blocked. A ban
\* blocks and removes every account of the group at once. An unblock lifts one
\* account's row; a restore needs the whole group unblocked.
\*
\* Code map (specs/tla/mapping.json):
\*   Offer    -> engine::insert_offer, links::has_seen, links::owns_track,
\*               engine::open_round, fill_in::Slot::tier
\*   Claim    -> engine::claim
\*   Skip     -> engine::skip
\*   Pass     -> fill_in_chain::pass_fill_in_unchanged
\*   Link     -> links::link_accounts
\*   Unlink   -> links::unlink_accounts
\*   Remove   -> leave::remove_event
\*   Ban      -> blocks::block (an account in the event: block and remove)
\*   Unblock  -> blocks::unblock
\*   Restore  -> leave::restore_removed
EXTENDS Naturals, FiniteSets

CONSTANTS Accounts, Tracks, Owner

VARIABLES linked, seen, touched, active, held, removed, blocked

vars == <<linked, seen, touched, active, held, removed, blocked>>

Pairs == Accounts \X Tracks

TypeOK ==
    /\ linked \subseteq Accounts \X Accounts
    /\ seen \subseteq Pairs
    /\ touched \subseteq Pairs
    /\ active \subseteq Pairs
    /\ held \subseteq Pairs
    /\ removed \subseteq Accounts
    /\ blocked \subseteq Accounts

\* The accounts of one person. At most one link per account, so one step of
\* neighbours is the whole group.
Neighbours(p) == {q \in Accounts : <<p,q>> \in linked}
Group(p) == {p} \cup Neighbours(p)

\* blocks::is_blocked: a block on any account of the person covers the person.
IsBlocked(p) == Group(p) \cap blocked /= {}

\* A turn that is offered or held.
Turn == active \cup held

Init ==
    /\ linked = {}
    /\ seen = {}
    /\ touched = {}
    /\ active = {}
    /\ held = {}
    /\ removed = {}
    /\ blocked = {}

\* An offer. The person is in the event, nobody holds the track, the person
\* holds nothing, and no account of the person has seen the track or seeded it.
Offer(a, t) ==
    /\ a \notin removed
    /\ \A b \in Accounts : <<b, t>> \notin Turn
    /\ \A u \in Tracks : <<a, u>> \notin Turn
    /\ \A q \in Group(a) : <<q, t>> \notin seen
    /\ \A q \in Group(a) : Owner[t] /= q
    /\ ~IsBlocked(a)
    /\ active' = active \cup {<<a, t>>}
    /\ UNCHANGED <<linked, seen, touched, held, removed, blocked>>

\* A claim is a receipt: the seen row is written here, not at the offer.
Claim(a, t) ==
    /\ <<a, t>> \in active
    /\ active' = active \ {<<a, t>>}
    /\ held' = held \cup {<<a, t>>}
    /\ seen' = seen \cup {<<a, t>>}
    /\ touched' = touched \cup {<<a, t>>}
    /\ UNCHANGED <<linked, removed, blocked>>

\* A skip before the claim is not a receipt.
Skip(a, t) ==
    /\ <<a, t>> \in active
    /\ active' = active \ {<<a, t>>}
    /\ UNCHANGED <<linked, seen, touched, held, removed, blocked>>

\* The host passes a held turn unchanged. The claim already wrote the row.
Pass(a, t) ==
    /\ <<a, t>> \in held
    /\ held' = held \ {<<a, t>>}
    /\ UNCHANGED <<linked, seen, touched, active, removed, blocked>>

\* The person's two accounts hold different turns in the open round. The link
\* moves nothing, so no track gets a second holder.
\*
\* The model links between turns, so every turn in the state was offered under
\* the group that the state shows. The engine also allows a link while both
\* accounts hold turns: a live turn is a past fact, and the link changes only
\* the offers that follow. This model does not build that case.
Link(a, b) ==
    /\ a /= b
    /\ a \notin removed
    /\ b \notin removed
    /\ Neighbours(a) = {}
    /\ Neighbours(b) = {}
    /\ \A t \in Tracks : <<a, t>> \notin Turn /\ <<b, t>> \notin Turn
    /\ linked' = linked \cup {<<a, b>>, <<b, a>>}
    /\ UNCHANGED <<seen, touched, active, held, removed, blocked>>

\* The unlink closes the pair. Nothing else changes, so the two accounts read
\* their own sets again.
Unlink(a, b) ==
    /\ <<a, b>> \in linked
    /\ linked' = linked \ {<<a, b>>, <<b, a>>}
    /\ UNCHANGED <<seen, touched, active, held, removed, blocked>>

\* The host removes a person. The held or offered turn is revoked and the
\* track returns to the pool. No seen row is written.
Remove(a) ==
    /\ a \notin removed
    /\ removed' = removed \cup {a}
    /\ active' = active \ {<<a, t>> : t \in Tracks}
    /\ held' = held \ {<<a, t>> : t \in Tracks}
    /\ UNCHANGED <<linked, seen, touched, blocked>>

\* D-110: the host bans a person. Every account of the group is blocked and
\* removed in one step, and every turn of the group is revoked. No seen row is
\* written. A block in advance of an account in the event is the same step.
Ban(a) ==
    /\ blocked' = blocked \cup Group(a)
    /\ removed' = removed \cup Group(a)
    /\ active' = active \ {<<q, t>> : q \in Group(a), t \in Tracks}
    /\ held' = held \ {<<q, t>> : q \in Group(a), t \in Tracks}
    /\ UNCHANGED <<linked, seen, touched>>

\* The host lifts the block row of one account. The person stays removed.
Unblock(a) ==
    /\ a \in blocked
    /\ blocked' = blocked \ {a}
    /\ UNCHANGED <<linked, seen, touched, active, held, removed>>

\* The host restores a removed person. A block on any account of the person
\* refuses it, so the host lifts the block first.
Restore(a) ==
    /\ a \in removed
    /\ ~IsBlocked(a)
    /\ removed' = removed \ {a}
    /\ UNCHANGED <<linked, seen, touched, active, held, blocked>>

\* The union rule: no account of a person has seen the track of a live turn,
\* except the account that holds it and wrote its own receipt.
NoGroupRepeat ==
    \A a \in Accounts, t \in Tracks :
        (<<a, t>> \in Turn) =>
            \A q \in (Group(a) \ {a}) : <<q, t>> \notin seen

\* The union rule for seeds: no account of a person seeded the track of a live
\* turn.
NoGroupOwn ==
    \A a \in Accounts, t \in Tracks :
        (<<a, t>> \in Turn) =>
            \A q \in Group(a) : Owner[t] /= q

\* A link never creates a second holder for one track.
AtMostOneActivePerTrack ==
    \A a, b \in Accounts, t \in Tracks :
        (<<a, t>> \in Turn /\ <<b, t>> \in Turn) => a = b

\* One person, one turn at a time.
AtMostOneTurnPerPerson ==
    \A a \in Accounts, t, u \in Tracks :
        (<<a, t>> \in Turn /\ <<a, u>> \in Turn) => t = u

LinkSymmetric ==
    \A a, b \in Accounts : <<a, b>> \in linked => <<b, a>> \in linked

\* Only a receipt writes the ledger. A link or a removal that copies a row
\* breaks the equality.
SeenOnlyByTouch == seen = touched

\* A removed person holds nothing.
NoTurnAfterRemove ==
    \A a \in Accounts : a \in removed => \A t \in Tracks : <<a, t>> \notin Turn

\* D-110: a blocked person never holds an offer or a turn.
NoBlockedTurn ==
    \A a \in Accounts, t \in Tracks : <<a, t>> \in Turn => ~IsBlocked(a)

\* D-110: a blocked person is out of the event. The offer guard repeats the
\* check, so a hand-made block row on an active account still gets no offer;
\* blocks.rs proves that case with a test.
BlockedIsOut ==
    \A a \in Accounts : IsBlocked(a) => a \in removed

Next ==
    \/ \E a \in Accounts, t \in Tracks : Offer(a, t)
    \/ \E a \in Accounts, t \in Tracks : Claim(a, t)
    \/ \E a \in Accounts, t \in Tracks : Skip(a, t)
    \/ \E a \in Accounts, t \in Tracks : Pass(a, t)
    \/ \E a, b \in Accounts : Link(a, b)
    \/ \E a, b \in Accounts : Unlink(a, b)
    \/ \E a \in Accounts : Remove(a)
    \/ \E a \in Accounts : Ban(a)
    \/ \E a \in Accounts : Unblock(a)
    \/ \E a \in Accounts : Restore(a)

Spec == Init /\ [][Next]_vars

=============================================================================
