# Scenario coverage

> <!-- GENERATED FILE — run `node scripts/trace-scenarios.mjs`; do not edit by hand. -->

Total: 480 scenarios. Mapped: 356. Pending: 124. Exempt: 0.

| Feature | Scenarios | Mapped | Pending | Exempt |
|---|---|---|---|---|
| `anonymity.feature` | 15 | 6 | 9 | 0 |
| `async_queue.feature` | 47 | 39 | 8 | 0 |
| `core_invariants.feature` (cucumber) | 7 | 7 | 0 | 0 |
| `deadlines_and_extensions.feature` | 35 | 25 | 10 | 0 |
| `delivery.feature` | 21 | 12 | 9 | 0 |
| `files.feature` | 29 | 18 | 11 | 0 |
| `fill_ins.feature` | 32 | 30 | 2 | 0 |
| `groups.feature` | 15 | 8 | 7 | 0 |
| `handover.feature` | 5 | 3 | 2 | 0 |
| `host_ui.feature` | 33 | 30 | 3 | 0 |
| `join_and_seed.feature` | 63 | 46 | 17 | 0 |
| `ops.feature` | 95 | 84 | 11 | 0 |
| `participation.feature` | 14 | 11 | 3 | 0 |
| `privacy.feature` | 8 | 2 | 6 | 0 |
| `reveal.feature` | 27 | 15 | 12 | 0 |
| `scheduling.feature` | 23 | 16 | 7 | 0 |
| `security.feature` | 10 | 3 | 7 | 0 |
| `ux_guidance.feature` | 1 | 1 | 0 | 0 |

## Unmapped scenarios

### `anonymity.feature`

- A participant view hides the owner (pending)
- The host store keeps a readable name (pending)
- Public progress does not expose a person (pending)
- The host planner shows the R1 seed band (pending)
- Comments are host and reveal only (pending)
- Skips stay private (pending)
- Stream-safe mode hides the mapping (pending)
- The host participation disclosure is visible (pending)
- A small event is not blocked or warned (pending)

### `async_queue.feature`

- An offer does not deliver a file (pending)
- The host starts and stops the queue explicitly (pending)
- Exposure completeness is reported, not forced (pending)
- A small async event uses N-1 rounds (pending)
- A large async event uses a capped length (pending)
- An async claimed deadline miss counts as seen (pending)
- The host deadline prompt does not auto-advance (pending)
- The event facts name both wave times (pending)

### `deadlines_and_extensions.feature`

- One classic round has one shared deadline (pending)
- The host opens at most one round at a time (pending)
- The host moves a whole round deadline (pending)
- A moved deadline does not reopen submitted work (pending)
- A second extension needs the host (pending)
- A third extension is refused (pending)
- A classic claimed deadline miss counts as seen (pending)
- The deadline decision card offers clear actions (pending)
- The extension decision card offers clear actions (pending)
- The host extends a deadline that passed days ago (pending)

### `delivery.feature`

- A claimed offer delivers one file (pending)
- A blocked DM uses a private thread (pending)
- A participant skips after claiming (pending)
- An expired offer does not mark the pair seen (pending)
- A file above the cap uses the fallback (pending)
- A receipt names the next action (pending)
- The host opens the next round (pending)
- A blocked reveal DM uses a private thread (pending)
- A repeated receipt is one message (pending)

### `files.feature`

- The allowlist blocks a forbidden type (pending)
- A format change is refused (pending)
- The pack check reports an unknown sample (pending)
- Added instruments and altered pack samples are allowed (pending)
- An oversized file uses the fallback (pending)
- A corrupt file is rejected (pending)
- The bot downloads an external link (pending)
- A stored file has a stable identity (pending)
- The host previews a module (pending)
- The app names what is lost without the audio tool (pending)
- An unreadable pack zip is refused (pending)

### `fill_ins.feature`

- A fill-in wins over a late original holder (pending)
- The empty fill-in review does not pass on Enter (pending)

### `groups.feature`

- The planner suggests groups (pending)
- Exhausted swap warns when it cannot fire (pending)
- An infeasible phase falls back to the global pool (pending)
- Unequal groups get a warning (pending)
- Hidden group membership (pending)
- The host sees the fun score (pending)
- The participant does not see the fun score (pending)

### `handover.feature`

- The host saves the sheet during the event (pending)
- A gap and a fill-in are explicit rows (pending)

### `host_ui.feature`

- The join card stops the retry advice while the bot is online (pending)
- The join card keeps the retry advice while the bot is not online (pending)
- A rejected bot token asks for a new token (pending)

### `join_and_seed.feature`

- A guild member joins by submitting a seed (pending)
- A signup without a seed is provisional (pending)
- The DM handshake gates joining (pending)
- Blocked DMs use a private thread (pending)
- Signup collects scheduling inputs (pending)
- The host opens Round 1 with the pack (pending)
- The host locks the roster (pending)
- A late seed waits for host approval (pending)
- A second seed replaces the first before the deadline (pending)
- A participant replaces a seed after the deadline (pending)
- A rejoin with replan needs the event option (pending)
- A paused or cooling-down participant does not count for the late track (pending)
- The starter pack is required with a review (pending)
- A seed above the limit is refused (pending)
- A seed of the wrong kind gets one sentence (pending)
- A join with a pack asks for the seed in the pack message (pending)
- A seed cancels the queued pack message (pending)

### `ops.feature`

- The host completes the setup wizard (pending)
- The app names a pasted client secret (pending)
- Closing the window keeps the bot online (pending)
- A second instance is refused (pending)
- The host restarts during an active event (pending)
- A failed command does not change state (pending)
- An audit entry without a reason shows no Reason label (pending)
- The audit log records an override (pending)
- A bot outage is visible (pending)
- The host runs a dry run (pending)
- The event library keeps a past event (pending)

### `participation.feature`

- The host records an away range (pending)
- Open schedule discloses the visible assignments (pending)
- A claim cap below the plan is not silent (pending)

### `privacy.feature`

- Joining records consent (pending)
- Telemetry is off by default (pending)
- Diagnostics are redacted (pending)
- Backups expire (pending)
- The album license is stated (pending)
- A display name change does not change identity (pending)

### `reveal.feature`

- The host triggers the reveal (pending)
- A reveal without the host action is refused (pending)
- Credits show the full history (pending)
- Skips show as anonymous gaps by default (pending)
- The presenter shows the lineage and the audio (pending)
- The presenter uses opaque audio URLs (pending)
- The host records a comment before the reveal (pending)
- The app exports the album package (pending)
- A large export uses the host choice (pending)
- The schedule is disclosed at the reveal (pending)
- A stream-safe reveal names untitled tracks after Show names (pending)
- The reveal reports the package publish state (pending)

### `scheduling.feature`

- A default classic event runs N total rounds (pending)
- The planner warns about overcrowding (pending)
- An infeasible schedule is refused (pending)
- The plan check explains a round that cannot be complete (pending)
- A replan creates a new commitment (pending)
- A replan has no cap (pending)
- Setup saves the current event (pending)

### `security.feature`

- The token never reaches the UI or a log (pending)
- File bytes never cross the IPC boundary (pending)
- An executable is blocked (pending)
- An archive bomb is refused (pending)
- A parser crash does not crash the app (pending)
- The bot uses no privileged intents or self-bot (pending)
- A co-host mapping view is audited (pending)
