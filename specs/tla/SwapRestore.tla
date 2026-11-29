----------------------------- MODULE SwapRestore -----------------------------
\* D-090: a restore during an event never gives a person a track again.
\*
\* The database holds the seen ledger and the outbox. A restore rolls both
\* back to the backup. Discord never rolls back: `got` is the bot's own DM
\* history, the track files that reached each person. After a restore, the
\* restore check is pending. Claims and sends wait. The check adds every
\* track in the DMs to the seen ledger and drops a queued file that is
\* already in the DM. Only then do claims and sends run again.
\*
\* Code map (specs/tla/mapping.json):
\*   Claim   -> engine::claim, inbound wait_for_backfill (held during the check)
\*   Send    -> DeliveryWorker::drain (returns at once while the check waits)
\*   Backup  -> backup::create_backup
\*   Restore -> backup::restore_backup + restore_recovery::mark_pending
\*   Check   -> restore_recovery::recover (apply, cancel_delivered_files)
EXTENDS Naturals, FiniteSets

CONSTANTS People, Tracks, Owner, MaxRestores

VARIABLES seen, outbox, got, backup, pending, restores, repeat, duplicate

vars == <<seen, outbox, got, backup, pending, restores, repeat, duplicate>>

Pairs == People \X Tracks

TypeOK ==
    /\ seen \subseteq Pairs
    /\ outbox \subseteq Pairs
    /\ got \subseteq Pairs
    /\ backup \in [seen : SUBSET Pairs, outbox : SUBSET Pairs]
    /\ pending \in BOOLEAN
    /\ restores \in 0..MaxRestores
    /\ repeat \in BOOLEAN
    /\ duplicate \in BOOLEAN

Init ==
    /\ seen = {}
    /\ outbox = {}
    /\ got = {}
    /\ backup = [seen |-> {}, outbox |-> {}]
    /\ pending = FALSE
    /\ restores = 0
    /\ repeat = FALSE
    /\ duplicate = FALSE

\* A new turn: the engine checks the owner and the seen ledger, records the
\* seen pair, and queues the track file. A turn on a track that the person
\* already got is a repeat.
Claim(p, t) ==
    /\ ~pending
    /\ p /= Owner[t]
    /\ <<p, t>> \notin seen
    /\ seen' = seen \cup {<<p, t>>}
    /\ outbox' = outbox \cup {<<p, t>>}
    /\ repeat' = (repeat \/ <<p, t>> \in got)
    /\ UNCHANGED <<got, backup, pending, restores, duplicate>>

\* The delivery worker sends one queued track file.
Send(p, t) ==
    /\ ~pending
    /\ <<p, t>> \in outbox
    /\ outbox' = outbox \ {<<p, t>>}
    /\ got' = got \cup {<<p, t>>}
    /\ duplicate' = (duplicate \/ <<p, t>> \in got)
    /\ UNCHANGED <<seen, backup, pending, restores, repeat>>

Backup ==
    /\ backup' = [seen |-> seen, outbox |-> outbox]
    /\ UNCHANGED <<seen, outbox, got, pending, restores, repeat, duplicate>>

\* The database goes back to the backup. Discord keeps every DM.
Restore ==
    /\ restores < MaxRestores
    /\ seen' = backup.seen
    /\ outbox' = backup.outbox
    /\ pending' = TRUE
    /\ restores' = restores + 1
    /\ UNCHANGED <<got, backup, repeat, duplicate>>

\* The restore check reads the bot's DMs and writes before any send.
Check ==
    /\ pending
    /\ seen' = seen \cup got
    /\ outbox' = outbox \ got
    /\ pending' = FALSE
    /\ UNCHANGED <<got, backup, restores, repeat, duplicate>>

Next ==
    \/ \E p \in People, t \in Tracks : Claim(p, t) \/ Send(p, t)
    \/ Backup
    \/ Restore
    \/ Check

Spec == Init /\ [][Next]_vars

\* No person works on the same track twice, across any number of restores.
NoRepeat == ~repeat

\* No track file reaches the same person twice.
NoDuplicateFile == ~duplicate

\* While the check waits, the database may miss DM tracks; after it, never.
SeenCoversDms == ~pending => got \subseteq seen
=============================================================================
