----------------------------- MODULE SwapRestore -----------------------------
\* D-090: a restore during an event never gives a person a track again.
\*
\* The database holds the seen ledger and the outbox. A restore rolls both
\* back to the backup. Discord never rolls back: `got` is the bot's own DM
\* and fallback-thread history, the track files that reached each person.
\* After a restore every person is unread, and a global pause stops all
\* claims and sends. The check reads one person at a time: it adds the
\* tracks in their DMs to the seen ledger and drops a queued file that is
\* already in a DM. The pause ends when every person is read, or when the
\* host chooses "Send to the others": then only unread people wait. A person
\* stays unread until a read succeeds or the host removes the person.
\*
\* Code map (specs/tla/mapping.json):
\*   Claim        -> engine::claim; InboundService::handle answers a held
\*                   person and drops the press
\*   Send         -> DeliveryWorker::drain via due_rows
\*   Backup       -> backup::create_backup
\*   Restore      -> backup::restore_backup + restore_recovery::mark_pending
\*   Read         -> restore_recovery::recover (one person, apply,
\*                   cancel_delivered_files)
\*   SendToOthers -> restore_recovery::send_to_others
\*   Remove       -> leave::leave_event (host), then recover drops the person
EXTENDS Naturals, FiniteSets

CONSTANTS People, Tracks, Owner, MaxRestores

VARIABLES seen, outbox, got, backup, paused, unread, removed, restores,
          repeat, duplicate

vars == <<seen, outbox, got, backup, paused, unread, removed, restores,
          repeat, duplicate>>

Pairs == People \X Tracks

TypeOK ==
    /\ seen \subseteq Pairs
    /\ outbox \subseteq Pairs
    /\ got \subseteq Pairs
    /\ backup \in [seen : SUBSET Pairs, outbox : SUBSET Pairs]
    /\ paused \in BOOLEAN
    /\ unread \subseteq People
    /\ removed \subseteq People
    /\ restores \in 0..MaxRestores
    /\ repeat \in BOOLEAN
    /\ duplicate \in BOOLEAN

Init ==
    /\ seen = {}
    /\ outbox = {}
    /\ got = {}
    /\ backup = [seen |-> {}, outbox |-> {}]
    /\ paused = FALSE
    /\ unread = {}
    /\ removed = {}
    /\ restores = 0
    /\ repeat = FALSE
    /\ duplicate = FALSE

\* True when nothing may reach person p.
Held(p) == paused \/ p \in unread \/ p \in removed

\* A new turn: the engine checks the owner and the seen ledger, records the
\* seen pair, and queues the track file. A turn on a track that the person
\* already got is a repeat.
Claim(p, t) ==
    /\ ~Held(p)
    /\ p /= Owner[t]
    /\ <<p, t>> \notin seen
    /\ seen' = seen \cup {<<p, t>>}
    /\ outbox' = outbox \cup {<<p, t>>}
    /\ repeat' = (repeat \/ <<p, t>> \in got)
    /\ UNCHANGED <<got, backup, paused, unread, removed, restores, duplicate>>

\* The delivery worker sends one queued track file.
Send(p, t) ==
    /\ ~Held(p)
    /\ <<p, t>> \in outbox
    /\ outbox' = outbox \ {<<p, t>>}
    /\ got' = got \cup {<<p, t>>}
    /\ duplicate' = (duplicate \/ <<p, t>> \in got)
    /\ UNCHANGED <<seen, backup, paused, unread, removed, restores, repeat>>

Backup ==
    /\ backup' = [seen |-> seen, outbox |-> outbox]
    /\ UNCHANGED <<seen, outbox, got, paused, unread, removed, restores,
                   repeat, duplicate>>

\* The database goes back to the backup. Discord keeps every DM.
Restore ==
    /\ restores < MaxRestores
    /\ seen' = backup.seen
    /\ outbox' = backup.outbox
    /\ paused' = TRUE
    /\ unread' = People \ removed
    /\ restores' = restores + 1
    /\ UNCHANGED <<got, backup, removed, repeat, duplicate>>

Mine(p, pairs) == {pair \in pairs : pair[1] = p}

\* The check reads one person back to the backup time. A failed or partial
\* read is a stutter: the person stays unread.
Read(p) ==
    /\ p \in unread
    /\ seen' = seen \cup Mine(p, got)
    /\ outbox' = outbox \ Mine(p, got)
    /\ unread' = unread \ {p}
    /\ paused' = (paused /\ unread \ {p} /= {})
    /\ UNCHANGED <<got, backup, removed, restores, repeat, duplicate>>

\* The host chooses "Send to the others".
SendToOthers ==
    /\ paused
    /\ paused' = FALSE
    /\ UNCHANGED <<seen, outbox, got, backup, unread, removed, restores,
                   repeat, duplicate>>

\* The host removes an unread person. The person gets nothing again.
Remove(p) ==
    /\ p \in unread
    /\ removed' = removed \cup {p}
    /\ unread' = unread \ {p}
    /\ paused' = (paused /\ unread \ {p} /= {})
    /\ UNCHANGED <<seen, outbox, got, backup, restores, repeat, duplicate>>

Next ==
    \/ \E p \in People, t \in Tracks : Claim(p, t) \/ Send(p, t)
    \/ \E p \in People : Read(p) \/ Remove(p)
    \/ Backup
    \/ Restore
    \/ SendToOthers

Spec == Init /\ [][Next]_vars

\* No person works on the same track twice, across any number of restores.
NoRepeat == ~repeat

\* No track file reaches the same person twice.
NoDuplicateFile == ~duplicate

\* Each person that the bot may reach has every DM track in the seen ledger.
SeenCoversDms == \A p \in People : ~Held(p) => Mine(p, got) \subseteq seen
=============================================================================
