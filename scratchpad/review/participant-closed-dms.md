# Wave review — participant whose DMs are closed (never installs anything)

Persona: joined the Discord server, runs `/swap join` in the guild, never receives or
opens a DM from the bot, never installs the host app, never opens the server inbox
unless something tells them to. Everything they know must come from the guild or
from a place Discord actively pushes.

Verdict: **cut off at the join step.** The outbound fallback works, but it is a
one-way mailbox in a channel the participant may not know about, and the join
message (the only place the seed ask lives) never reaches the fallback at all.

| Question | Answer |
|---|---|
| Do I learn the swap exists? | Yes, if I read the announcement channel. Join and status posts are channel posts (`engine.rs:3570`). |
| Can I join? | No. `/swap join` acknowledges, then the only seed ask is sent as a direct DM whose `DmClosed` error is dropped. No fallback, no audit, no host alert. |
| Do I get the file? | Only if I find the private thread the worker makes, one per delivery row, under the host/alert channel, with no mention. |
| Do I know a deadline is near? | Only if I look in that thread. Reminders there have no ping, and `/swap status` also bypasses the fallback. |
| What happens to my turn if nothing reaches me? | Classic: the offer silently expires, the track moves on, nobody is told. Claimed: it stays overdue for a host decision. Async: the pair counts as seen and my turn ends. |

## The chain, in order

### 1. Learn the swap exists — yes, by accident of channel reading

- The start post says: "{} has started. Your first tracks arrive in your DMs."
  (`engine.rs:3570`). For this persona that sentence is false: the bot cannot DM
  them.
- The one pinned status post (`status_post.rs`) and the join instruction post
  (`engine.rs:9082`) are channel posts and are visible. So the event is
  discoverable; nothing tells the participant that DMs will not work for them.

### 2. Join — this is where it breaks

`/swap join` flow (`inbound.rs:3319-3390`):

1. `inbound.rs:3337` sends the ephemeral acknowledgement first:
   `ACK_TEXT = "Got it. The bot answers in your direct messages."` (`inbound.rs:3021`).
   That is the last thing this participant sees.
2. `handle_join` (`inbound.rs:1189`) runs `signup` (`inbound.rs:1291`), so the
   participant row exists and the roster counts them.
3. The seed ask is built (`inbound.rs:1315-1342`) and sent with a **direct**
   `send_dm` at `inbound.rs:1344-1363`:
   ```rust
   if let Ok(message_id) = self.discord.send_dm(...).await { ... }
   ```
   A `DmClosed` error is dropped on the floor. There is no `PendingDelivery` row,
   so the `DeliveryWorker` never sees it, the private-thread fallback never runs,
   no audit entry is written, and no host alert is queued.
4. The starter pack row (`enqueue_pack_after_join`, `inbound.rs:867-906`) is only
   created while Round 1 is already open. During normal signup the round is not
   open, so `Ok(false)` and there is no row to rescue the join DM.
5. `start_event` does enqueue pack rows for every `SignedUp` participant once the
   seed round opens (`engine.rs:1089-1116`) — but only when the host configured a
   pack. A no-pack event gives this persona nothing at all.

Result: signed up in the database, invisible in the only channel that could tell
them what to do, and the host is not told. At the seed deadline the participant
has no seed; the event proceeds without them and they are never sent the "you were
left out" message (no such effect exists; the seedless path is
`HoleReason::NoSeed`, `engine.rs:5081`).

### 3. The file — outbound fallback exists, inbound does not

Success path when a delivery row meets `DmClosed` (`delivery.rs:880-1028`):

- Only `DiscordError::DmClosed` starts the fallback (`delivery.rs:887`).
  `NoMutualGuild` gets no fallback and fails outright (`permanent`,
  `delivery.rs:2132`).
- A private thread is created under `fallback_channel` named "Monsquaz Swap
  delivery" (`delivery.rs:901-906`), the thread id is stored on the row before the
  post (`delivery.rs:907`), then the user is added (`delivery.rs:913`).
- Copy, offer/claim/skip buttons, files, packs, cards and reveal DMs are all
  reproduced (`delivery.rs:917-1028`). Track-card message ids are recorded
  (`delivery.rs:1016-1027`).
- The row is then marked **sent** (`delivery.rs:1342`), counted as sent, and only
  `delivery.fallback` is audited (`delivery.rs:1348`).

Three problems:

- **One thread per delivery row.** `fallback_thread_id` lives on the delivery row,
  not on the participant. An offer, the track file, a reminder and the reveal each
  make a separate "Monsquaz Swap delivery" thread, all in the same channel. A
  participant who finds one of them has no reason to find the rest, and the file
  caption says only "send it back here".
- **No active signal.** The message has no user mention (`offer_content`,
  `delivery.rs:579-581`; `named()` only prefixes the event name). Discord's only
  signal is in-server thread membership; there is no DM and no push that this
  persona will see. The whole design assumes they open the server and notice a
  thread list.
- **The thread is under the host/alert channel.** `live_runtime.rs:95-98` sets
  `fallback_channel = alert_channel_id`, and `host_alert_channel`
  (`backup_host.rs:871`) prefers `settings.host_channel_id` over the announcement
  channel. So the participant's delivery thread is created inside the host's staff
  channel. Unverified live: whether an invited thread member can open a private
  thread in a channel they cannot view. If they cannot, the fallback is invisible
  while still being marked delivered.
- Staff with Manage Threads in that channel can read every participant thread and
  the files in it before the reveal. The track is anonymous, but the material is
  not hidden from moderators, and nothing cleans these threads up after the event.

### 4. The fatal inbound gap — the fallback is write-only

`twilight.rs:433-456` maps a message to `InboundEvent::DmAttachment` only when:

```rust
if message.guild_id.is_none() && !message.author.bot { ... }
```

A private thread is a guild channel, so `guild_id` is `Some`. Nothing else in
`swap-discord` or `swap-engine` reads participant attachments from a thread:
`fetch_dm_after` opens a DM (`http.rs:323`), and the thread reader
(`fetch_own_threads`) exists only for restore recovery. Therefore:

- "Send your file here" (`track_file_caption`, `delivery.rs:613`; pack caption,
  `engine.rs:983`) and "send that one file here" are instructions this participant
  **cannot follow**. A file posted in the fallback thread is ignored: no receipt,
  no rejection, no error, no host alert.
- A seed, an edited track, a title and every other attachment are lost the same
  way. Buttons and slash commands still work (they are interactions), so the
  participant can claim, skip, extend and leave, and then cannot deliver the work
  they claimed.

### 5. Do you know a deadline is near? — only from the thread you cannot see

- The 50/80/95 percent reminders and the post-deadline prompt are `Effect::Prompt`
  / `Effect::ClaimReminder` rows (`engine.rs:9793-10018`, `engine.rs:9701-9714`),
  so they do reach the fallback thread with an Extend button. No ping, no DM, no
  status-post change names the person.
- Claim reminders are cancelled once the offer is no longer open
  (`delivery.rs:1537`), and an offer that expired without the participant ever
  seeing it produces no message at all.
- Quiet hours defer reminders (`engine.rs` due step), which is fine, but the
  "deferred" sentence is only visible in the thread.
- `/swap status` repeats the direct-DM mistake: it tries `edit_dm`, then
  `send_dm`, and drops the error (`inbound.rs:2302-2323`). So the one command a
  participant would use to discover their state is silent for them, even though
  `/swap pause` and `/swap resume` use the durable `notify` path.

### 6. What happens to your turn

- **Offer, classic** (`engine.rs:9649-9705`): at the claim deadline the assignment
  becomes `Expired`, the track goes to `AwaitingHandoff`, one audit line
  "Offer expired" is written, and `report.expired_offers` increments. There is no
  `Effect::Dm` and no `Effect::HostAlert`. The participant loses a turn they never
  knew about, the host is not told, and the "no repeat" rule is not triggered
  (correctly, per the invariant).
- **Offer, async**: same expiry path; the claim reminder was the only warning.
- **Claimed, classic**: overdue turns stay open with an open host decision
  (`engine.rs:9840-9875`), so no silent auto-advance. The participant is stuck
  overdue because they cannot see the prompt or send the file; the host sees "a
  track deadline needs a host decision" and must resolve it.
- **Claimed, async**: `miss_claimed` (`engine.rs:9723-9782`) records the pair as
  `deadline_missed` (seen), marks the turn skipped-after-claim, requeues the
  track, DMs "your turn is over" (into the unseen thread) and alerts the host.
  This is the harshest outcome: a turn is burned with no chance to act.
- **Seedless**: no offer is ever made, so no reminders and no turn. The signup
  simply evaporates at the seed deadline; the roster report shows `NoSeed`.
- **No repeat / anonymity**: both survive the fallback (outbound only, no identity
  in copy). The fallback copy keeps the event name and the track code, which is
  allowed; no owner identity leaks.

### 7. What the host sees

- A successful fallback marks the row sent (`delivery.rs:1342`) and writes only
  `delivery.fallback` with `{"kind": ...}` (`delivery.rs:1343-1351`). Mission
  control and the outbox therefore say "delivered", and no `HostAlert` is queued.
- A failed fallback (thread creation or member add fails) does fail the row, audit
  `delivery.failed`, and queue "A delivery needs host attention"
  (`delivery.rs:1407-1445`); `a_failed_fallback_marks_failed_and_alerts_the_host`
  covers this. So the host hears only about the loud failure, never about the
  quiet "the person will never look there".
- A failed join DM is not a row, so there is no alert and no audit at all. The
  host cannot tell a participant who received the ask from one who did not.

## Secondary findings

1. **No test covers a closed-DM join.** `crates/swap-engine/tests/*` have no
   `DmClosed` case; the only closed-DM test is the transport-level
   `a_blocked_dm_answers_50007_and_allows_again` (`crates/swap-e2e/tests/simulator.rs:495`).
   The fallback tests use an already-queued delivery row
   (`delivery.rs:2979-3340`), which is exactly the path the join DM skips.
2. **The join DM is not durable at all.** Transient failures (timeout, 5xx) also
   lose it: one attempt, no nonce, no retry, no row. This is a departure from
   "Discord is transport, not storage" for the most important message of the
   event.
3. **Copy promises a channel the persona does not have.** "Your first tracks
   arrive in your DMs" and "Got it. The bot answers in your direct messages" are
   both false here. The join card should say what happens when a DM cannot be
   sent, or the bot should switch to the thread and say so.
4. **Thread reuse is per row, not per person** (`fallback_thread_id` on the
   delivery row, `delivery.rs:898-907`), so a person can accumulate many threads.
   `fallback_reuses_the_thread_after_a_crash` only proves a retry of one row.
5. **No cleanup.** Fallback threads are not archived or deleted after the event;
   participant files persist in the host channel.
6. **`NoMutualGuild` is not fallback-able** (`delivery.rs:887`), so a person who
   left the guild only produces a host alert.

## What would make this persona work (smallest set)

1. Send the join DM through `enqueue_pending` (`PendingDelivery::Dm`) so the
   worker and the fallback see it; today it is the one direct send on the critical
   path.
2. Have the fallback thread be readable: accept participant attachments from a
   thread the bot made, or put a clear `allowed` link/one-time upload path in the
   thread copy. Without this the fallback cannot complete a turn.
3. One thread per participant, not per row, and a mention on the first post
   (`<@id>` in an otherwise unchanged sentence) so Discord actually notifies.
4. Put the thread in the announcement channel (or verify a participant can open a
   thread in the host channel), and alert the host once per participant when the
   first fallback row is used, instead of silently counting it as delivered.
5. Route `/swap status` through the durable path too.

## Not checked / risk

- Live Discord behaviour of adding a user to a private thread in a channel they
  cannot view, and whether the thread-added inbox entry produces a notification
  on mobile with DMs disabled. This decides whether the fallback is merely bad or
  completely invisible.
- Whether the announcement channel is a thread-capable channel type in the setup
  UI (private threads in announcement channels are allowed, but the bot needs
  `CREATE_PRIVATE_THREADS`; a failure lands in `delivery.failed`).
- Restore recovery reads thread messages and claims (`restore_recovery.rs`,
  `fetch_own_threads`), so a fallback claim is recoverable even though a
  fallback attachment is not.
