# Decided Gherkin backlog — one verdict per entry

Status: **applied**. Phase 1 landed in `specs/features/`; Phase 2 holds are
listed under "Held entries". Branch `docs/gherkin-apply` supersedes PR #181.

Result: 480 scenarios, 356 mapped, 124 pending (was 370 / 265 / 105). The new
text adds 110 scenarios; 89 of them carry a `// scenario:` mapping in the same
commit. The 21 remaining new scenarios have no test, so they carry `@pending`.
The pending share falls from 28.4 to 25.8 percent. Every scenario that was
mapped before is still mapped.

Source: `docs/ui/reviews/GHERKIN_PROPOSALS.md` (PR #178, 103 merged entries).
This file supersedes the "undecided" form of that dossier. Entry ids are kept
(`J-01`, `DL-02`, `F-03`, …) so the owner can refer to them.

## The one rule

**The merged product is the truth. The specification follows it.**
Every verdict below was checked against the shipped tree: the code string, the
test that maps the scenario, a decision in `./bin/project decision list`, or a
row in `docs/EVENT_SETTINGS.md`. Where an entry needs new behaviour it is not
an editing decision and it is marked `ESCALATE`.

## How to read one entry

- **DROP** — applied, a duplicate, a no-op, or superseded by the surviving
  rival. One line gives the reason.
- **KEEP-AS-IS** — the proposed text is correct and consistent. Paste it as it
  stands.
- **REWRITE** — the wording is fixed. The block is the final text.
- **ESCALATE** — the entry needs a product decision or a code change. It carries
  one question and the consequence of each option.

Conventions used in every final text:

- Control labels are quoted as the shipped UI renders them (`grep ui/src`).
  Domain nouns stay in the glossary form; `bot token` is the domain noun even
  where the UI prints "bot key" (open question in the escalate list).
- `@pending` stays on a scenario until the same commit adds its
  `// scenario:` comment. Remove the tag in that commit, never before
  (D-038, `ai-rules/GHERKIN.md`).
- A rename of a mapped scenario is listed in the escalate list. Do not rename
  a mapped scenario without the one-line test comment change in the same
  commit.

## Counts

| Verdict | Entries |
|---|---|
| REWRITE | 54 |
| DROP | 40 |
| KEEP-AS-IS | 6 |
| ESCALATE | 3 |
| **Total** | **103** |

Four of the rewrites also rename a mapped scenario. They appear in the escalate
list as renames (H-08, J-01, DL-02, P-02).

---

## The contradictions, resolved

48 behaviours, one surviving entry each: the 46 conflicts in the dossier plus
two found while checking the code (rows 47 and 48). The rival that lost is named
with the evidence that killed it.

| # | Behaviour | Rivals | Survivor | Evidence |
|---|---|---|---|---|
| 1 | Setup maps roles | O-01 A | no roles | `docs/SETUP.md:55` "does not map Discord roles" |
| 2 | Test DM recipient | O-01 A vs B | application owner, then a member | `ui/src/views/BotSetup.tsx:1330` |
| 3 | One channel or two | O-04 vs `ops.feature:28` | two channels | `BotSetup.tsx:1172`, `:1222` |
| 4 | Channel edit with or without the token | O-02 two names | with the stored token | `BotSetup.test.tsx` "changes the server … without the token" |
| 5 | A crash can repeat a send | O-05 | current scenario only | `ops.feature:86`; the long window has no test |
| 6 | Restore warning wording | O-06 A vs B | neither; rewrite | `ui/src/views/Backups.tsx:1412` |
| 7 | Restore card for another bot account | O-07 A vs B | A | `Backups.tsx:993` |
| 8 | Second restore escape | O-08 `SEND WITHOUT CHECK` vs `ops.feature:248` | the shipped action only | `Backups.tsx:1115` "Send to the others" |
| 9 | Audit reason on every row | O-09 `lock-audit` vs `carry-and-status` | label only when a reason exists | `ui/src/views/AuditLog.tsx:246` |
| 10 | Round as a word or a code | O-09 `MSW-248` vs `msw-238` | `R2..RN` (domain), no scenario | `ai-rules/DOMAIN.md:21` |
| 11 | First-run numbering | O-10 D vs H-18 | two surfaces, both dropped | `MissionControl.tsx:967` (1–3), `Setup.tsx:333` |
| 12 | First-run next step | O-10 B vs X-02 | O-10 | `MissionControl.tsx:924` |
| 13 | Join asks for the cap | J-01 A/C vs B/D | B | `preferences.rs:167` |
| 14 | Join asks for the timezone | J-01 C | no; the status command does | `inbound.rs:1204` |
| 15 | Cap menu includes the maximum | J-01 B vs J-09 | includes it | `preferences.rs:207` |
| 16 | "handoff budget" | J-02 | "claim cap" | `ai-rules/DOMAIN.md:27` |
| 17 | Refused-seed names | J-04 (7 × one name) | six unique names | `ai-rules/GHERKIN.md:98` |
| 18 | Late-seed copy | H-09 vs J-07 | H-09 | `ui/src/views/mission/phase.ts:75` |
| 19 | Skip gap surface | R-02 vs `anonymity.feature:71` | lineage keeps the gap | `ui/src/views/Reveal.tsx:589` |
| 20 | Untitled-track warning | R-06 A/B/C | B model | `Reveal.tsx:982` |
| 21 | Publish entry points | R-07 invented `Current` | `host_ui.feature:107` | `App.test.tsx` reveal journey |
| 22 | Pending turn blocks publish | R-07 vs `reveal.feature:15` | `reveal.feature:15` | `Reveal.tsx:124` |
| 23 | Stream-safe host tools | H-10/R-10 vs `reveal.feature:87` | tools stay, names hide | `ui/src/App.test.tsx:777` |
| 24 | Stream-safe duplicate scenario | H-10 vs R-10 | H-10 | same behaviour |
| 25 | Reveal DM names the owner | R-05 vs R-12 | no owner | `delivery.rs` reveal DM test |
| 26 | Blocker list layout | R-11 A/B/C | keep the name, add the link | `Reveal.tsx:423` "Review the turns" |
| 27 | Allowlist or track format | F-01/F-02 vs `files.feature:7` | allowlist today | `ui/src/views/Setup.tsx:1310` (D-087 not built) |
| 28 | One module in a template pack | F-02 vs F-05 | F-02 | `crates/swap-engine/tests/pack_upload.rs:95` |
| 29 | Bot starts without the audio tool | F-04 vs old rule | starts | `src-tauri/src/live_runtime.rs:90` (D-091) |
| 30 | Missing audio tool copy | F-04 | the capability, not the sentence | `src-tauri/src/audio.rs:117` |
| 31 | Pack lock rule twice | F-05 internal | one scenario | `pack_upload.rs:134` |
| 32 | Pack picker file kinds | F-05 vs F-02 | F-05 owns the picker | `ui/src/PackUpload.test.tsx` |
| 33 | Offer DM layout | D-01 A/B/C | one line, then one help button | `delivery.rs:466` |
| 34 | Skip cost in the offer | D-01 A vs C | behind "What happens?" | `delivery.rs:469` |
| 35 | Offer names the track code | D-01 A vs `async_queue.feature:11` | no code in the offer | `delivery.rs:466` |
| 36 | Ephemeral-answer rename | D-03 | current name stays | `classic_flow.rs:5932` mapping |
| 37 | Extension controls | DL-02 A/B/C | A: one Extend + confirm | D-094; `inbound.rs:1761` |
| 38 | Extension double press | DL-02 A vs `:169` | both hold | `inbound.rs:1875` token |
| 39 | First-extension wording | DL-03 | current wording | `participant_commands.rs` first-extension test |
| 40 | Round opens with stranded tracks | DL-04 vs H-14 | the host passes first | `engine.rs:4119` `TurnUnresolved` |
| 41 | Missed-turn confirm copy | DL-05 A vs B vs safe | A model | `MissionControl.tsx:451` `initialFocusId` |
| 42 | Cancel on the deadline card | H-12/safe vs `:115` | Keep waiting | `MissionControl.tsx:461` |
| 43 | Fill-in due time | FI-03 vs D-040/settings | D-069 and DOMAIN | `fill_in.rs:344`, `DOMAIN.md:279` |
| 44 | Fill-in pass behind a dialog | FI-01 B vs safe | confirm dialog | `FillInLauncher.tsx:739` |
| 45 | Empty dialog can pass | FI-04 vs FI-02 | no pass | `FillInLauncher.tsx:614-615` |
| 46 | A second close action | H-12 vs H-02 | Dismiss all (existing) | `host_ui.feature:39` |
| 47 | Help text names a command | P-04 vs `ops.feature:66` | names no command | `participant_commands.rs:212` (no `/swap` text) |
| 48 | Restore check before the lock | O-08 vs `ops.feature:329` | no check before the lock | D-090; `restore_recovery.rs:215` |

Two consequences of rows 35 and 45 are companion edits in the same commit:
`async_queue.feature:11` must stop claiming that the offer names the track code,
and `fill_ins.feature` owns the "no pass" rule instead of a second dialog
scenario.

---

## `specs/features/ops.feature`

#### O-01 — REWRITE — `ops.feature` — The host completes the setup wizard

Status: applied in this PR.

Rivals merged: A drops the roles, B names the test recipient. Both are right, so
both land together (`docs/SETUP.md:55`, `BotSetup.tsx:1330`).

```gherkin
  @pending
  Scenario: The host completes the setup wizard
    Given a new installation
    When the host completes the setup wizard
    Then the app validates the bot token
    And the app shows the bot identity
    And the host invites the bot to the server
    And the host maps the announcement channel and the reveal channel
    And the bot sends a test direct message to the owner of the bot application
    And the app creates a sample event
```

#### O-02 — REWRITE — `ops.feature` — bot setup and the saved connection

Applied in part. HOLD: "code grant", "channel cannot post", and "fallback without private threads" have no shipped code (specs/features/ops.feature).

Twelve scenarios. The two channel-edit names are one behaviour: the
`map-token` name survives, the `botsetup` name dies (row 4). Paste each
scenario with `@pending`; drop the tag in the commit that adds its mapping from
`botsetup-gherkin.txt:113-134` and `map-token-gherkin.txt`.

```gherkin
  @pending
  Scenario: The app checks a pasted token without a button
    Given the setup dialog without a bot connection
    When the host pastes a bot token
    Then the app validates the token
    And the host does not select a validate button

  @pending
  Scenario: The app names a pasted client secret
    Given the setup dialog without a bot connection
    When the host pastes the client secret of the application
    Then the app tells the host to copy the token from the Bot page
    And the app does not send the value to Discord

  @pending
  Scenario: The app stops when the invite requires a code grant
    Given a bot application with the code grant setting on
    When the host pastes the bot token
    Then the app tells the host to turn off the code grant setting
    And the app links to the Bot page of that application
    And the app does not show the invite

  @pending
  Scenario: The invite uses the application id and the needed permissions
    Given a valid bot token
    When the app makes the invite link
    Then the invite names the application id of the bot
    And the invite asks for the bot scope and the command scope
    And the invite asks for the permissions to post, attach files, and use private threads

  @pending
  Scenario: The app finds the server after the invite
    Given a valid bot token and a bot in no server
    When the host adds the bot to one server
    Then the app finds the server without a refresh action
    And the app selects that server

  @pending
  Scenario: The app refuses a channel where the bot cannot post
    Given a valid bot token and a server
    And a channel that hides itself from the bot role
    When the host saves that channel as the reveal channel
    Then the app refuses the save
    And the app names the missing permission and the channel

  @pending
  Scenario: The app refuses a fallback channel without private threads
    Given a valid bot token and a server
    And the private-thread fallback is on
    When the host saves an announcement channel where the bot cannot open private threads
    Then the app refuses the save
    And the app names the missing thread permission

  @pending
  Scenario: The host changes the server and channels with the stored token
    Given a saved bot connection
    When the host chooses "Change server or channels"
    Then the app loads the servers with the stored token
    And the app does not ask for the bot token
    When the host selects the server, an announcement channel, and a reveal channel
    And the host saves the connection
    Then the app keeps the stored token
    And the app stores the new channel ids

  @pending
  Scenario: The member picker needs the server members intent
    Given a saved bot connection
    And the server members intent is off
    When the host opens the test message step
    Then the app sends the test to the bot owner
    And the app does not show the member picker
    And the app links to the Bot page to turn on the intent

  @pending
  Scenario: No bot token is stored on this computer
    Given a new installation
    When the host opens "Connect the Discord bot"
    Then the app says that no bot token is stored on this computer
    And the app shows the bot token field

  @pending
  Scenario: The host replaces the stored bot token
    Given a saved bot connection
    When the host pastes a new bot token
    And the host saves the connection
    Then the app replaces the stored token in the operating system keychain

  @pending
  Scenario: A failed channel request does not ask for the stored token
    Given a saved bot connection
    When a channel request fails
    Then the app reports what happened and what to do
    And the app does not ask the host for the bot token
```

#### O-03 — DROP — `ops.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `ops.feature:31` and mapped at `ui/src/BotSetup.test.tsx:91`. The
two sharpenings are optional copy, not behaviour.

#### O-04 — DROP — `ops.feature`

Status: applied. The proposal is dropped; no spec text changed.

The shipped setup keeps two channels: the reveal channel is separate
(`BotSetup.tsx:1172`, `:1222`), and `ops.feature:28` refuses the same channel
twice. The proposal's owner note is in no decision.

#### O-05 — DROP — `ops.feature`

Status: applied. The proposal is dropped; no spec text changed.

The first half is `ops.feature:86`. The second half needs the undefined term
"nonce" and has no test; no code path promises a repeat after the window.

#### O-06 — REWRITE — `ops.feature` — The restore wizard warns about an old backup

Status: applied in this PR.

Neither rival: A weakens the current step, and B says the restore removes audit
entries. The app removes the claims and the submissions (`Backups.tsx:1412`).

```gherkin
  Scenario: The restore wizard warns about an old backup
    Given event data with audit entries after the backup time
    When the host chooses the backup
    Then the app warns that the backup is older than the event data
    And the app says that the restore removes the claims and the submissions after the backup
    And the app says that the bot reads its own DMs and finds each track that it sent after the backup
```

#### O-07 — REWRITE — `ops.feature` — A restore check with a different bot account does not end

Status: applied in this PR.

A wins. The shipped card says "same bot account", "backups never hold the bot
key", and offers the paste action (`Backups.tsx:993`).

```gherkin
  Scenario: A restore check with a different bot account does not end
    Given a backup that belongs to another bot account
    When the restore check runs
    Then the restore check does not end
    And the app says that the host must connect the same bot account as the backup
    And the app says that a backup never holds the bot token
    And the app offers "Paste a new key" beside "Reconnect bot"
```

#### O-08 — REWRITE — `ops.feature` — restore-check residuals

Status: applied. The scenario and its test comment are renamed in this PR.

Four scenarios survive. `SEND WITHOUT CHECK` dies (row 8). Five quoted
scenarios are already in the file (row 8 note) and are not repeated.

```gherkin
  @pending
  Scenario: A restore before the roster lock needs no restore check
    Given a backup from before the roster lock
    When the host restores the backup
    Then the bot starts sending without a restore check
    And the app marks no track as seen from the DMs

  @pending
  Scenario: The restore check waits for the bot token after a restore
    Given a completed restore
    And no bot token in the operating system keychain
    When the bot would send
    Then the bot sends nothing
    And the app offers one action to add the bot token

  @pending
  Scenario: The restore wizard refuses a backup from a newer app
    Given a backup record from a newer app version
    When the host chooses the backup
    Then the app refuses the restore
    And the app tells the host to update the app
    And the app does not change the event data

  @pending
  Scenario: A failed restore offers its fix
    Given a restore that stops before it installs the backup
    When the restore check ends
    Then the app does not change the event data
    And the app offers one action for the cause
```

Companion edit in the same commit: `ops.feature:329` has a `Given` from before
the roster lock, so D-090 runs no check. Replace that scenario with the first
scenario above.

#### O-09 — REWRITE — `ops.feature` — audit log

Status: applied in this PR.

Two survive. "Every row shows a reason" dies (row 9). The rest are a design
gate (narrow window, scroll cue), a copy rule, or a restatement.

```gherkin
  @pending
  Scenario: An audit row opens with the full reason and the change
    Given an audit row for a deadline move
    When the host opens the row
    Then the app shows the full reason as text
    And the app shows each changed value before and after
    And the app shows the actor, the subject, and the time

  @pending
  Scenario: An audit entry without a reason shows no Reason label
    Given an audit entry without a reason
    When the host reads the audit log
    Then the entry shows no Reason label
    And the entry still shows its action and its time
```

The shipped row detail is `ui/src/views/AuditLog.tsx:270-320`. The label rule is
`:243`.

#### O-10 — REWRITE — `ops.feature` — setup readiness

Status: applied in this PR.

The readiness check is shipped (`Setup.tsx:83`). The pack row is information
(`Setup.tsx:1679`). Drop the copy assertions (D, E, F in the source): they have
no actor and the design gate owns them.

```gherkin
  @pending
  Scenario: The setup review blocks an event that the bot cannot announce
    Given a bot that is not configured
    When the host opens the setup review
    Then the readiness check shows the bot as not connected
    And the app shows a link to connect the bot
    And Create event is not available
    And the app says to connect the bot before the event

  @pending
  Scenario: The setup review blocks an event without a server and channels
    Given a configured bot
    And no server, announcement channel, or reveal channel
    When the host opens the setup review
    Then the readiness check shows the server and channels as not chosen
    And the app shows a link to choose the server and channels
    And Create event is not available
    And the app says to choose the server and both channels first

  @pending
  Scenario: The first-run card follows the missing setup step
    Given a configured bot
    And no mapped server or channels
    When the host opens the first run
    Then the channel step shows an action
    And the primary action is "Choose the server and channels"
    And "Start setup" is not shown

  @pending
  Scenario: The starter pack row is information, not a gate
    Given a setup with a starter pack type that needs a file
    When the host opens the setup review
    Then the readiness check shows the pack as a note
    And Create event is available
    And the reason for the primary action does not name the pack

  @pending
  Scenario: A new event adds the pack after it is created
    Given a new event with a starter pack type that needs a file
    When the host opens the setup review
    Then the readiness check says that the pack arrives after the event exists
    And Create event is available
```

#### O-11 — REWRITE — `ops.feature` — first start and new install

Applied in part. HOLD: "event screens open with an event in every phase" is a fixture chore; keep it for the fixture PR.

The three quoted scenarios are already in `host_ui.feature` (119, 145, 154).
Three new scenarios survive; the palette one is a UI noun and the new-database
one is covered by `ops.feature:515`.

```gherkin
  @pending
  Scenario: A new install shows the first-run guidance
    Given a new installation with no event
    When the host opens the app
    Then the app shows the three setup steps
    And the app shows one primary action for the next step

  @pending
  Scenario: An event screen in a new install shows the create path
    Given a new installation with no event
    When the host opens an event screen
    Then the screen shows the path to create an event
    And the screen shows no error

  @pending
  Scenario: The event screens open with an event in every phase
    Given the fixed engine fixtures for every event phase
    When the host opens each event screen
    Then each screen shows its phase
    And no screen shows an error
```

#### O-12 — DROP — `ops.feature`

Status: applied. The proposal is dropped; no spec text changed.

A runbook, not a behaviour. `scripts/app-smoke.sh` is the recorded verification
command in `AGENTS.md`.

#### O-13 — REWRITE — `ops.feature` — The host deletes a partial backup

HOLD: the app has no per-backup delete. Incomplete backups stay until Delete all backups (Backups.tsx:840-843).

"Partial backup" is the term that `ops.feature:185` already uses. The behaviour
ships (`Backups.test.tsx` "deletes an incomplete backup after a confirm").

```gherkin
  @pending
  Scenario: The host deletes a partial backup
    Given a backup folder with one complete backup and one partial backup
    When the host chooses Delete for the partial backup
    Then the app asks the host to confirm
    And the app removes the partial backup
    And the app keeps the complete backup
    And the app records the deletion in the audit log
```

---

## `specs/features/host_ui.feature`

#### H-01 — DROP — `host_ui.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `host_ui.feature:29`, including the four choices and the "no dialog"
step. `wave1` quotes a `When` that no file has.

#### H-02 — DROP — `host_ui.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `host_ui.feature:39` and mapped twice. Both proposals rename a mapped
scenario and replace a correct step with a passive one.

#### H-03 — DROP — `host_ui.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `host_ui.feature:67`. The residual is the same rule in two wordings.
The shipped wording is "only one Reconnect bot action".

#### H-04 — DROP — `host_ui.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `host_ui.feature:74`. The rename breaks
`ui/src/App.test.tsx:154`, and "status pill" is a UI noun.

#### H-05 — DROP — `host_ui.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `host_ui.feature:14`, step for step.

#### H-06 — DROP — `host_ui.feature`

Status: applied. The proposal is dropped; no spec text changed.

The proposal adds a layout clause ("above the round and seed cards") to a
correct step. Layout is the design gate, not a behaviour.

#### H-07 — REWRITE — `host_ui.feature` — participant row menu

Status: applied in this PR.

The two outlines are correct behaviour. Replace the named person with the actor
type and use the shipped menu items.

```gherkin
  @pending
  Scenario Outline: The host uses a participant menu with a mouse
    Given a participant with the status <status>
    When the host opens the participant menu with a mouse
    And the host chooses <item>
    Then the app runs <item> for the participant
    And the app shows <result>
    And the app closes the menu

    Examples:
      | status | item         | result                 |
      | Ready  | Pause        | the pause message      |
      | Paused | Resume       | the resume message     |
      | Ready  | Away dates   | the away form          |
      | Ready  | Mark as left | the leave confirmation |
      | Left   | Restore      | the restore confirmation |

  @pending
  Scenario Outline: The host uses a participant menu from the keyboard
    Given a participant with the status <status>
    When the host opens the participant menu from the keyboard
    And the host chooses <item>
    Then the app runs <item> for the participant
    And the app shows <result>
    And the app closes the menu

    Examples:
      | status | item         | result                 |
      | Ready  | Pause        | the pause message      |
      | Paused | Resume       | the resume message     |
      | Ready  | Away dates   | the away form          |
      | Ready  | Mark as left | the leave confirmation |
      | Left   | Restore      | the restore confirmation |
```

#### H-08 — REWRITE + RENAME — `host_ui.feature` — the join phase primary action

Status: applied. The scenario and its test comment are renamed in this PR.

The shipped primary action is "Close joining" with a confirmation; "Copy join
instructions" is secondary (`MissionControl.tsx:191-201`). The current name
"starts with the copy action" is therefore false. Both proposals describe the
shipped behaviour; A is the clearer text. **Rename needs approval**: the mapped
test is `ui/src/App.test.tsx:1057`.

```gherkin
  Scenario: The join phase closes joining from its primary action
    Given a join phase with open seed intake and missing seeds
    When the host opens mission control
    Then "Close joining" is the primary action
    And "Copy join instructions" is a secondary action
    And the app asks the host to confirm before it closes joining
```

If the owner refuses the rename, keep the old name and accept that it is false.

#### H-09 — REWRITE — `host_ui.feature` — join card states

Status: applied in this PR.

Seven survive out of nine. `MSW-252`'s "does not say Joining is closed" dies
(row 18/19); "A closed join card sells no join" becomes a plain statement; the
`msw-243` restatement dies.

```gherkin
  @pending
  Scenario: The join card closes on the seed deadline
    Given a seed round whose seed deadline passed
    When the host opens mission control
    Then the join card says that joining is closed

  @pending
  Scenario: The join card closes when every seed is in
    Given a seed round where every expected seed arrived
    When the host opens mission control
    Then the join card says that every seed is in
    And the join card asks the host to close the round

  @pending
  Scenario: A closed join card shows no join step
    Given a closed seed round
    When the host opens mission control
    Then the join card shows the closed state
    And the join card shows no join step
    And the join card shows no join command

  @pending
  Scenario: The join card stops the retry advice while the bot is online
    Given an open seed round
    And an online gateway
    When the host opens mission control
    Then the join card shows the join command once
    And the join card shows no run-it-again advice

  @pending
  Scenario: The join card keeps the retry advice while the bot is not online
    Given an open seed round
    And a gateway that reconnects
    When the host opens mission control
    Then the join card shows the run-it-again advice

  @pending
  Scenario: The join card names a late seed only when one waits
    Given a closed seed round with one late seed
    When the host opens mission control
    Then the card shows that one late seed waits
    And the page line shows that one late seed waits for the host

  @pending
  Scenario: The join card names no late seed when none waits
    Given a closed seed round with no late seed
    When the host opens mission control
    Then the app shows no late seed text

  @pending
  Scenario: The irreversible late-seed choice is not the default
    Given a late seed that waits for the host
    When the host opens mission control
    Then the Accept seed choice comes first
    And the Accept seed choice is the primary action
    And the Decline choice is a secondary action
    And each choice shows its consequence
```

#### H-10 — REWRITE — `host_ui.feature` — The reveal opens stream-safe

Status: applied in this PR.

Host tools stay. The shipped note says "The host tools name no one, so they stay
while names are hidden" (`App.test.tsx:777`), and role labels are shipped
(`Reveal.tsx:197`).

```gherkin
  Scenario: The reveal opens stream-safe
    Given a reveal package that is not published
    When the host opens the reveal show
    Then stream-safe mode is on
    And the app hides participant names
    And the app shows a role label in place of each name
    And the app keeps the host tools
```

Companion edit: `reveal.feature:87` keeps the false step "hides the host
tools". Delete that @pending duplicate scenario (R-10 is dropped for the same
reason).

#### H-11 — DROP — `host_ui.feature`

Status: applied. The proposal is dropped; no spec text changed.

The two layout scenarios are proven by `scripts/design-check.sh` (D-093,
D-092). A toast row and an action bar are design gate, not domain behaviour.
And "640 by 400" is a pixel assertion.

#### H-12 — REWRITE — `host_ui.feature` — the rejected bot token

Status: applied in this PR.

Three of four die: the bot card rule restates `host_ui.feature:67`; "one close
action" contradicts Keep waiting (row 42); "Close all" restates Dismiss all
(row 46).

```gherkin
  @pending
  Scenario: A rejected bot token asks for a new token
    Given a saved bot connection
    When Discord rejects the bot token
    Then the app says that Discord rejected the token
    And the app offers one action to paste a new token
    And the app keeps the other settings
```

The term "bot key" is a glossary question; see the escalate list.

#### H-13 — REWRITE — `host_ui.feature` — one bot state

Status: applied in this PR.

Five scenarios collapse to one. The four "names a …" variants restate
`host_ui.feature:67` and `:74`; the cross-surface rule is new and shipped
(`App.test.tsx:208`).

```gherkin
  @pending
  Scenario: The app shows one bot state on every surface
    Given a bot that is reconnecting
    When the host opens mission control, settings, and the restore card
    Then each surface names the same bot state
    And each surface names the same next step for the bot
```

#### H-14 — DROP — `host_ui.feature`

Status: applied. The proposal is dropped; no spec text changed.

The auto-pass scenario contradicts the shipped refusal (`engine.rs:4119`
`TurnUnresolved`; row 40). The pass happens first, and DL-04 owns it. "The first
round is Round 1" is a tautology.

#### H-15 — REWRITE — `host_ui.feature` — A host action does not freeze the window

HOLD: no test can force a delay, so the ordering of the second answer is not observable (review B).

"Window thread" is an implementation noun. State the observable result.

```gherkin
  @pending
  Scenario: A host action does not freeze the window
    Given the host app window
    When the host starts an action that reads the database or the disk
    Then the app answers another action before this one ends
```

#### H-16 — DROP — `host_ui.feature`

Status: applied. The proposal is dropped; no spec text changed.

The join preview and the reveal-post preview do not exist in the app. `grep -rn
"Preview" ui/src` finds only the restore preview and CSS class names. The
derived cap "at most 11" is a third rule beside `EVENT_SETTINGS.md`. The rest is
design gate or phantom text.

#### H-17 — DROP — `host_ui.feature`

Status: applied. The proposal is dropped; no spec text changed.

"The bot card and the pill show one bot state" duplicates H-13 and
`host_ui.feature:67`; the phase line, badge, and step strip are UI nouns and
pixel assertions.

#### H-18 — DROP — `host_ui.feature`

Status: applied. The proposal is dropped; no spec text changed.

The first-run card numbers 1–3 (`MissionControl.tsx:967`) and the setup wizard
numbers its own steps (`Setup.tsx:333`): two surfaces, so there is no conflict
to fix. "Rail" is a UI noun and the design gate owns numbering.

---

## `specs/features/join_and_seed.feature`

#### J-01 — REWRITE + RENAME — `join_and_seed.feature` — the join claim cap

Status: applied. The scenario and its test comment are renamed in this PR.

B wins. A and C would remove the cap question, which `DOMAIN.md:27` and
`EVENT_SETTINGS.md` require; the shipped DM states the maximum and offers a
lower limit (`preferences.rs:167`, `inbound.rs:1204`). The current name says
"asks for the claim cap and the timezone with buttons", and neither is true: the
DM states the cap, and the timezone step lives in the status command.
**Rename needs approval**: the mapped test is
`crates/swap-engine/tests/participant_commands.rs:803`.

```gherkin
  Scenario: The join DM states the maximum and offers a lower limit
    Given a flexible classic event with 8 editing rounds that is open for signups
    When a guild member uses the join command
    Then the bot sends a DM that says the member edits up to 8 tracks
    And the DM has a "Keep maximum" button and a "Set a lower limit" button
    And the "Keep maximum" button is the primary button
    And the DM has no claim cap number button

  @pending
  Scenario: A member who presses nothing keeps the maximum
    Given a member who reads the join DM of a flexible event
    When the member presses no button
    Then the app records the maximum as the claim cap of the member
    And the app records no change in the audit log

  @pending
  Scenario: The lower limit picker lists every cap up to the maximum
    Given a flexible classic event with 8 editing rounds
    And a member who sees the join DM
    When the member presses "Set a lower limit"
    Then the bot lets the member pick each cap from 1 to 8
    And the picker names the smallest and the largest cap
    And the picker has an "Other number…" option

  @pending
  Scenario: A picker choice sets the claim cap one time
    Given a member who sees the claim cap picker
    When the member picks the cap 3
    Then the app records the cap 3 one time
    And the bot says that the member edits at most 3 tracks
    When the member picks the cap 3 again
    Then the app records no further change

  @pending
  Scenario: The other number form sets the claim cap one time
    Given a member who sees the claim cap picker
    When the member presses "Other number…"
    Then the bot opens one form with one number field
    When the member sends the number 5
    Then the app records the cap 5 one time
    And the bot says that the member edits at most 5 tracks

  @pending
  Scenario: The claim cap form refuses a number above the maximum
    Given a flexible classic event with 8 editing rounds
    When a member sends the number 12 in the claim cap form
    Then the app does not change the claim cap
    And the bot names the maximum of 8

  @pending
  Scenario: The claim cap form refuses text
    Given a member who sends a word in the claim cap form
    Then the app does not change the claim cap
    And the bot asks for a whole number in the allowed range
```

Companion edit in the same commit: `join_and_seed.feature:59`
`An async join skips the claim cap step` says the DM has region buttons. The
shipped async join carries no button and says that the host sets the cap
(`inbound.rs:1206`). Replace its two steps with:

```gherkin
    Then the app records the host claim cap for the member
    And the DM says that the host sets how many tracks the member edits
```

#### J-02 — REWRITE — `join_and_seed.feature` — Signup collects the scheduling inputs

Status: applied in this PR.

The current @pending scenario says signup records away dates and notification
preferences. Signup records the display name, the timezone, and the claim cap;
away dates are a host action in People (`engine.rs:1881`). "Handoff budget" is a
banned synonym (`DOMAIN.md:27`).

```gherkin
  @pending
  Scenario: Signup collects the scheduling inputs
    Given a guild member who joins
    Then the app records the display name of the member
    And the app records the timezone of the member
    And the app records the claim cap of the member
```

#### J-03 — DROP — `join_and_seed.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `join_and_seed.feature:141`, step for step. The source says
"NOT CHANGED IN CODE" and it is right.

#### J-04 — REWRITE — `join_and_seed.feature` — refused seed reasons

Status: applied in this PR.

Six scenarios shared one name. The product distinguishes four causes, not six,
so the four truthful scenarios keep unique names and the rest are dropped:
the shipped refusal copy is one sentence for any other cause
(`inbound.rs:3245`). A richer per-cause message is a code change.

```gherkin
  @pending
  Scenario: A seed above the limit is refused with the limit
    Given a swap that accepts 8 MiB
    When a member sends a seed of 9 MiB
    Then the app refuses the seed
    And the bot says that the seed is larger than the event allows
    And the bot says to send a smaller file
    And the app does not store the seed

  @pending
  Scenario: An Ogg seed is refused
    Given an event that allows the .ogg extension
    When a member sends an Ogg seed
    Then the app refuses the seed
    And the bot says to send WAV, FLAC, or MP3 instead
    And the app does not store the seed

  @pending
  Scenario: A zip seed is refused
    Given an event whose saved allowlist contains the .zip extension
    When a member sends a zip file as a seed
    Then the app refuses the seed
    And the bot says to send the module file itself
    And the app does not store the seed

  @pending
  Scenario: A seed of the wrong kind gets one sentence
    Given an event whose track format is IT
    When a member sends an executable file as a seed
    Then the app refuses the seed
    And the bot says that the seed file is not allowed
    And the bot tells the member to check the format and the size
    And the app does not store the seed
```

#### J-05 — ESCALATE — `join_and_seed.feature` — The host learns about a refused seed

HOLD: the owner decision on a host alert for a refused seed is open.

The code sends no host alert when a seed is refused (`grep -r "refused seed"`
returns none), so the scenario describes new behaviour. The exact-prose step
must go either way.

**Question:** must the bot tell the host that a member's seed was refused?

- **Yes** — add one host alert in code (one audit entry, one DM), then land the
  scenario without the exact-prose step. Cost: a new engine effect and a test.
- **No** — drop the scenario. The member still gets the reason, and the host sees
  no seed from that person.

#### J-06 — REWRITE — `join_and_seed.feature` — pack ordering

Status: applied in this PR.

Three survive. The "three steps" message does not ship; the shipped pack ask is
one sentence (`engine.rs:992`, `inbound.rs:1214`). The seed cancels the queued
pack message (`classic_flow.rs:1856`).

```gherkin
  @pending
  Scenario: A join with a pack asks for the seed in the pack message
    Given a seed round that is open with a required starter pack
    When a person joins with the join command
    Then the bot sends the pack message
    And the pack message asks for the seed
    And the join message says that the pack asks for the seed
    And the pack message comes before the seed receipt

  @pending
  Scenario: A seed cancels the queued pack message
    Given a person who joined during the seed round with a pack
    And the pack message is still in the outbox
    When the person sends a seed
    Then the bot cancels the pack message
    And the bot sends the seed receipt
    And the bot does not ask for that seed again

  @pending
  Scenario: A reconnect does not send the starter pack twice
    Given a person who received the starter pack
    When the bot reconnects
    Then the bot sends no second starter pack
```

#### J-07 — DROP — `join_and_seed.feature`

Status: applied. The proposal is dropped; no spec text changed.

Duplicate of H-09, which owns the late-seed copy. One entry survives.

#### J-08 — DROP — `join_and_seed.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied: the eleven quoted scenarios are at
`join_and_seed.feature:280-347`. The two residual wordings are equal in meaning
and need no review.

#### J-09 — REWRITE — `join_and_seed.feature` — join bounds

Status: applied in this PR.

One scenario. The shipped bounds are 1..rounds, capped at 20
(`preferences.rs:126`, `:136`). The rival's "the menu does not list the maximum"
dies (row 15).

```gherkin
  @pending
  Scenario: The join bounds follow the editing rounds
    Given a flexible classic event with 12 editing rounds
    When a guild member uses the join command
    Then the bot says that the member edits up to 12 tracks
    And the bot says that the lowest claim cap is 1
    When the member presses "Set a lower limit"
    Then the picker lists each cap from 1 to 12
```

#### J-10 — REWRITE — `join_and_seed.feature` — the timezone step

Status: applied in this PR.

Change the existing scenario's `Given`; do not add a second scenario. The
timezone step starts in the status message (`participant_commands.rs:1227`).
The bot answers, it does not edit the DM, so the "edits the same DM" step goes.

```gherkin
  Scenario: The member picks a timezone by region and zone
    Given a member who sees the region buttons from the status message
    When the member presses Skip
    Then the app keeps the host timezone for the member
    And the bot names that timezone
    When the member presses a region and then a zone
    Then the app records the timezone
```

#### J-11 — DROP — `join_and_seed.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `join_and_seed.feature:280` and `:314`. The residual is wording only.

---

## `specs/features/reveal.feature`

Mapping rule for this file: the two KEEP-AS-IS entries land in the same commit
as their `// scenario:` comments. If no test covers one of them yet, tag that
scenario `@pending` instead.

#### R-01 — DROP — `reveal.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `reveal.feature:126`, both steps.

#### R-02 — DROP — `reveal.feature`

Status: applied. The proposal is dropped; no spec text changed.

The current @pending scenario already matches the shipped lineage, which shows
"Gap · no edit" (`Reveal.tsx:589`). The proposal rewrites the wrong surface (the
bot post) and moves the rule out of `anonymity.feature:71`. Keep both current
texts; no change.

#### R-03 — DROP — `reveal.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `reveal.feature:31`: "stepped in" and round order without numbers.

#### R-04 — DROP — `reveal.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `reveal.feature:139` and `:149`. The residual is the same rule in
another wording.

#### R-05 — KEEP-AS-IS — `reveal.feature` — the reveal DM family

Status: applied in this PR.

Correct and consistent. The DM names no other participant, which kills R-12
(row 25).

```gherkin
  Scenario: Each participant gets the reveal and their own credits in a DM
    Given an event whose assignments are all resolved
    And a participant who edited tracks in the event
    When the host presses Reveal
    Then the bot sends that participant one DM
    And the DM states that the reveal is live
    And the DM names each track that the participant edited
    And the DM gives the title of each track that the participant edited
    And the DM states that the participant edited each named track
    And the DM names the reveal channel as the place of the album
    And the DM names no other participant

  Scenario: A second publish sends no second reveal DM
    Given a participant who received the reveal DM
    When the host presses Reveal again
    Then the app refuses the reveal
    And the bot does not send a second reveal DM
    And a restart of the app does not send a second reveal DM

  Scenario: A person who left gets no reveal DM
    Given a participant who left the event before the reveal
    When the host presses Reveal
    Then the bot sends no reveal DM to that person
    And the bot sends the reveal DM to each participant who stayed
```

#### R-06 — REWRITE — `reveal.feature` — untitled tracks

Status: applied in this PR.

B's interaction model is shipped (`Reveal.tsx:982`, `:989`). Exact prose goes.

```gherkin
  @pending
  Scenario: The publish dialog names each untitled track
    Given the album has four tracks with no title
    When the host chooses Publish reveal
    Then the app says how many tracks have no title
    And the app lists each untitled track with a "Name this track" action
    And the app says that each untitled track publishes as an untitled track

  @pending
  Scenario: A stream-safe reveal names untitled tracks after Show names
    Given the album has an untitled track
    And participant names are hidden on the reveal show
    When the host chooses Publish reveal
    Then the app says that the host must show names to name the track
```

#### R-07 — REWRITE — `reveal.feature` — one publish dialog

Status: applied in this PR.

The first proposal is right; the second duplicate dies (row 22).

```gherkin
  @pending
  Scenario: The mission reveal and the reveal show use one publish dialog
    Given every round is complete
    And the album has an untitled track
    When the host chooses "Reveal event" in mission control
    Then the app shows the publish dialog
    And the dialog states the anonymity promise once
    And the dialog names the untitled track
    When the host chooses Publish reveal
    Then the app publishes the reveal to the reveal channel
```

#### R-08 — REWRITE — `reveal.feature` — the reveal ZIP

Status: applied in this PR.

The toast shows the saved path (`App.tsx:1125`), so the exact-sentence proposal
and its "no absolute path" step are both wrong.

```gherkin
  @pending
  Scenario: The reveal ZIP names the file and says where it saved it
    Given the host exports the reveal ZIP
    Then the app saves one ZIP file with the reveal name
    And the app says where it saved the file
```

#### R-09 — DROP — `reveal.feature`

Status: applied. The proposal is dropped; no spec text changed.

`reveal.feature:39` publishes comments with attribution, and `:78` records a
host comment. The only new idea, the author label "Host", is shipped
(`App.test.tsx` "attributes the host's own note to the host").

#### R-10 — DROP — `reveal.feature`

Status: applied. The proposal is dropped; no spec text changed.

Duplicate of H-10 and it carries the false "hides the host tools" step. Delete
the @pending scenario at `reveal.feature:86-91` in the H-10 commit.

#### R-11 — REWRITE — `reveal.feature` — The reveal is refused while work is pending

Status: applied in this PR.

Keep the mapped name (`crates/swap-engine/tests/classic_flow.rs:491`). A's
rename dies (row 26). The shipped list has one action per turn (`Reveal.tsx:833`).

```gherkin
  Scenario: The reveal is refused while work is pending
    Given a turn still needs a decision
    When the host tries to publish the reveal
    Then the app refuses the reveal
    And the app names each blocking turn
    And the app offers "Fix this turn" for each blocking turn
    And the app offers "Review the turns"
```

#### R-12 — DROP — `reveal.feature`

Status: applied. The proposal is dropped; no spec text changed.

It contradicts R-05, and the shipped reveal DM names no seed owner (row 25).

#### R-13 — KEEP-AS-IS — `reveal.feature` — the package publish state

Status: applied in this PR.

Correct and consistent. Map its test in the same commit.

```gherkin
  Scenario: The reveal reports the package publish state
    Given the host publishes the reveal
    And the app reloads the reveal package
    When the package is not published
    Then the reveal show does not say that it is published
    And the reveal show names the blockers
```

---

## `specs/features/files.feature`

#### F-01 — ESCALATE — `files.feature` — the allowlist and the track format

HOLD: D-087 is accepted but not built. The spec waits for its code PR.

D-087 is accepted (`./bin/project decision show D-087`) but not built: event
settings still carry `allowed_extensions` (`crates/swap-engine/src/settings.rs:206`)
and Setup still renders "Allowed file types" (`ui/src/views/Setup.tsx:1310`).
The current scenario therefore tells the truth today, and both proposals
describe the future code.

**Question:** does the spec lead the code for D-087, or wait for it?

- **Lead** — paste B's text now with `@pending`. Risk: the spec describes a
  setting that the app does not show until the D-087 PR lands.
- **Wait** — keep the current allowlist scenario and move F-01 and F-02 into the
  D-087 code PR, where its tests prove the text.

Recommendation: wait. D-087 touches `EVENT_SETTINGS.md` row 6 and Setup, so its
PR already carries the scenario work.

#### F-02 — ESCALATE — `files.feature` — track format family

HOLD: same as F-01. The pack-without-a-module rule landed through F-05.

Same question as F-01. The eight scenarios need the D-087 code and its
`crates/swap-engine/tests/track_format.rs`, which does not exist on `main`. The
one scenario to keep regardless of the answer is
`A starter pack without a module template is refused`, because that rule ships
today (`crates/swap-engine/tests/pack_upload.rs:95`) and F-05 also asks for it
(row 28). Take it from F-05's final text; do not duplicate it here.

**Question:** same as F-01 — lead or wait?

#### F-03 — KEEP-AS-IS — `files.feature` — the audio scrub family

Status: applied in this PR.

Clean: `EVENT_SETTINGS.md` §6 requires all four rules, and the tests exist
(`crates/swap-files/src/audio.rs`, `crates/swap-engine/src/prepare.rs`). Map in
the same commit.

```gherkin
  Scenario: Audio tags are removed before delivery
    Given a WAV, FLAC, or MP3 seed with artist and title tags
    When the app prepares the file for delivery
    Then the app removes every tag from the file
    And the audio data in the delivered file is the same as in the original
    And the app records the removed tag types for the host
    And the app keeps the untouched original in the host vault

  Scenario: An Ogg file is refused
    Given an event that allows the .ogg extension
    When a participant sends an Ogg file
    Then the app rejects the file
    And the bot tells the participant to send WAV, FLAC, or MP3
    And the app does not store the file as a track version

  Scenario: A zip seed or edit is refused
    Given an event whose saved allowlist contains the .zip extension
    When a participant sends a zip file as a seed or an edit
    Then the app rejects the file
    And the bot tells the participant to send the module file itself
    And the app does not store the file as a track version

  Scenario: An audio file with an unknown layout is refused
    Given an audio seed with text between the audio frames
    When the app prepares the file for delivery
    Then the app rejects the file
    And the app does not deliver the file
```

#### F-04 — REWRITE — `files.feature` — the audio tool

Status: applied in this PR.

D-091 ships: a missing tool does not stop the bot, the bundled copy wins over
PATH, and the app names what is lost (`live_runtime.rs:90`, `audio.rs:151`).
The clean-install preview belongs to `scripts/app-smoke.sh`, not to Gherkin.

```gherkin
  @pending
  Scenario: The bot starts without the audio tool
    Given a clean install with no openmpt123 next to the app or on PATH
    When the host starts the bot
    Then the bot connects to Discord
    And the app delivers modules
    And the app marks the A/B audio check as unverified
    And the app says that the audio preview is off

  @pending
  Scenario: The bundled audio tool wins over PATH
    Given the app ships openmpt123
    And PATH has another openmpt123
    When the app finds the audio tool
    Then the app uses the bundled copy
    And the app says that the copy is bundled

  @pending
  Scenario: The app names what is lost without the audio tool
    Given no openmpt123 is available
    When the host opens the preview
    Then the app says that the preview needs the audio tool
    And the app says that the A/B audio check is unverified
```

#### F-05 — REWRITE — `files.feature` — pack upload

Status: applied in this PR.

Nine survive. The two pack-lock rules merge (row 31). The banner scenario and
the seed-round copy scenario are UI copy, not behaviour.

```gherkin
  @pending
  Scenario: A starter pack that is too large names its size and the limit
    Given a draft event with a starter pack
    When the host uploads a pack above the file size limit
    Then the app refuses the pack
    And the app names the file size and the limit
    And the app tells the host to choose a smaller file

  @pending
  Scenario: A starter pack of the wrong kind names the accepted kinds
    Given a draft event with a starter pack
    When the host uploads a file that the pack type does not take
    Then the app refuses the pack
    And the app names the pack type and the file kind
    And the app names the kinds that the pack type accepts

  @pending
  Scenario: A template pack zip needs one module
    Given a draft event with a module template and samples pack
    When the host uploads a zip with no module
    Then the app refuses the pack
    And the app names the missing module and the module kinds

  @pending
  Scenario: A template pack zip holds one module format
    Given a draft event with a module template and samples pack
    When the host uploads a zip with two module formats
    Then the app refuses the pack
    And the app names both module formats
    And the app tells the host to keep one format

  @pending
  Scenario: The pack stays locked after the seed round opens
    Given a draft event with an uploaded pack
    When the host opens the seed round
    And the host uploads another pack
    Then the app refuses the pack
    And the app names the lock time
    And the app states that the event keeps its pack

  @pending
  Scenario: A no-pack event refuses a pack
    Given a draft event that takes no pack
    When the host uploads a pack
    Then the app refuses the pack
    And the app tells the host where to change the pack type

  @pending
  Scenario: An empty pack file is refused
    Given a draft event with a starter pack
    When the host uploads an empty file
    Then the app refuses the pack
    And the app tells the host to choose a file with content

  @pending
  Scenario: An unreadable pack zip is refused
    Given a draft event with a starter pack
    When the host uploads a zip that the app cannot open
    Then the app refuses the pack
    And the app tells the host to choose the file again

  @pending
  Scenario Outline: The pack picker offers only the files that the pack type takes
    Given a draft event with the pack type <pack type>
    When the host opens the pack picker
    Then the picker offers <offered>
    And the picker offers no other kind

    Examples:
      | pack type                 | offered                    |
      | module template + samples | a zip and one module       |
      | samples only              | a zip                      |
      | reference track           | one module and one audio track |
```

#### F-06 — REWRITE — `files.feature` — The host adds a file for a participant

Status: applied in this PR.

Active voice, no passive intake step.

```gherkin
  @pending
  Scenario: The host adds a file for a participant
    Given a participant holds a claimed track
    And the participant cannot send the edited file through Discord
    When the host chooses the participant's file
    Then the app runs the same intake as a participant upload
    And the app records the file as the submission of the participant
    And the pair stays seen
    And the app sends one short direct message to the participant
    And the app writes one audit entry with the real time
```

---

## `specs/features/delivery.feature`

#### D-01 — REWRITE — `delivery.feature` — the offer DM

Status: applied in this PR.

A wins on layout and cost (rows 33-35). The shipped buttons are Claim, Skip,
"What happens?", and "Leave event" (`delivery.rs:537`).

```gherkin
  Scenario: An offer DM carries buttons for that offer
    Given a participant with an open offer
    When the bot sends the offer DM
    Then the offer names the deadline and no track code
    And the DM carries a Claim button, a Skip button, a "What happens?" button, and a "Leave event" button
    And the Claim button claims only that offer
    And the Skip button skips only that offer
    And the "What happens?" answer says that Skip counts the track as seen
```

Companion edit: `async_queue.feature:11` says the offer names the track code.
Replace that step with `Then the participant receives the claim deadline`.

#### D-02 — DROP — `delivery.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `delivery.feature:109`, `:115`, and `:121`.

#### D-03 — DROP — `delivery.feature`

Status: applied. The proposal is dropped; no spec text changed.

The current name is true: a Claim, Skip, or extension button does get one
answer, and the claimed-track case covers the Extend button. The rename would
break the mapping at `crates/swap-engine/tests/classic_flow.rs:5932`.

#### D-04 — REWRITE — `delivery.feature` — An old offer button changes nothing

Status: applied in this PR.

The exact sentence goes; assert the effect.

```gherkin
  @pending
  Scenario: An old offer button changes nothing
    Given a participant with an offer button from an offer that ended
    When the participant presses that button
    Then the app does not change an assignment
    And the bot says that the offer ended
```

#### D-05 — KEEP-AS-IS — `delivery.feature` — A blocked reveal DM uses a private thread

Status: applied in this PR.

A second path beside `delivery.feature:30`, not a duplicate.

```gherkin
  @pending
  Scenario: A blocked reveal DM uses a private thread
    Given a participant with a blocked direct message
    When the host presses Reveal
    Then the bot creates or uses a host-approved private thread
    And the bot sends the reveal DM there
```

#### D-06 — KEEP-AS-IS — `delivery.feature` — A repeated receipt is one message

Status: applied in this PR.

Correct and consistent.

```gherkin
  @pending
  Scenario: A repeated receipt is one message
    Given a participant who sent a seed
    And the bot sent the seed receipt
    When the bot reconnects and reads the same seed message again
    Then the outbox holds one seed receipt for that participant
    And the participant gets one direct message
```

#### D-07 — REWRITE — `delivery.feature` — late accepted file

Status: applied in this PR.

Keep the accepted case only; the refused case duplicates
`deadlines_and_extensions.feature:134`.

```gherkin
  @pending
  Scenario: A late accepted file gets a final receipt
    Given an overdue track with an open host decision
    And the participant sends a file after the deadline
    When the app stores the file
    Then the bot sends one receipt
    And the receipt says that the file is in
    And the receipt says that the file was late and is the final version
    And the receipt names no deadline
```

#### D-08 — DROP — `delivery.feature`

Status: applied. The proposal is dropped; no spec text changed.

Add the receipt steps to `delivery.feature:38` `A participant skips after
claiming`. One scenario owns the skip.

#### D-09 — DROP — `delivery.feature`

Status: applied. The proposal is dropped; no spec text changed.

A copy invariant with no test and no observable domain result. The host copy gate
covers host copy; a bot-copy snapshot is a UI test, not a scenario.

---

## `specs/features/deadlines_and_extensions.feature`

#### DL-01 — REWRITE — `deadlines_and_extensions.feature` — the outage alert

Status: applied in this PR.

D-054 and the shipped re-join note support both steps. "Re-join note" is the
shipped term (`ui/src/views/mission/Queue.tsx:292`). Replace the one step at
`:152` with two.

```gherkin
    And the alert names the outage window for the join command
    And the alert offers one action that posts the re-join note in the announcement channel
```

#### DL-02 — REWRITE + RENAME — `deadlines_and_extensions.feature` — the Extend button

Status: applied. The scenario and its test comment are renamed in this PR.

A wins. D-094 retires the 1/6/12 hour buttons and the reminder carries one
Extend button that asks first (`inbound.rs:1761`). **Rename needs approval**: the
mapped test is `crates/swap-engine/tests/participant_commands.rs:1840`, whose
body already asserts the Extend button.

```gherkin
  Scenario: The deadline reminder carries one Extend button
    Given a participant with a claimed track
    When the bot sends a deadline reminder
    Then the DM carries one Extend button and one "Leave event" button
    And the DM has no hour button
    When the participant presses Extend
    Then the bot asks the participant to confirm the request
    And the app does not request an extension yet
    When the participant presses Confirm
    Then the app records one extension of 6 hours
    And the bot shows the new deadline
```

Keep `A double press of an extension button is one request` and
`Another member cannot use a participant's buttons` as they stand (row 38).

Separate code/decision gap, not part of this entry: D-094 also says
`/swap extend` answers with the same confirmation, but the command still offers
hour buttons (`inbound.rs:1960`). See the escalate list.

#### DL-03 — DROP — `deadlines_and_extensions.feature`

Status: applied. The proposal is dropped; no spec text changed.

A wording change tied to the hour buttons that D-094 retires. The current step
"requests a 6-hour extension" is true for `/swap extend` and names no control.

#### DL-04 — REWRITE — `deadlines_and_extensions.feature` — rounds and unresolved turns

Status: applied in this PR.

The current @pending scenario is true and keeps its name. The proposal changes a
different rule, so it lands as a second scenario (row 40).

```gherkin
  @pending
  Scenario: The host opens at most one round at a time
    Given a classic event with one open round
    When the host opens another round
    Then the app refuses the open
    And the host must resolve the active assignment first

  @pending
  Scenario: A round with an unresolved turn does not close
    Given a classic round with one turn that has no submission and no host pass
    When the host opens the next round
    Then the app refuses the open
    And the app names the round and the track of the blocking turn
    When the host passes the track unchanged
    Then the round has no unresolved turn
```

#### DL-05 — REWRITE — `deadlines_and_extensions.feature` — the deadline decision card

Status: applied in this PR.

A wins: the shipped dialog focuses Keep waiting (`MissionControl.tsx:451`).
Exact prose goes.

```gherkin
  @pending
  Scenario: The deadline decision card offers clear actions
    Given a deadline decision card for a participant
    Then the host can extend the assignment by 1, 6, or 12 hours
    And the host can mark the turn missed
    And the host can keep waiting
    And every action records an audit entry
    And marking the turn missed records the pair as seen
    When the host marks the turn missed
    Then the app asks the host to confirm
    And the confirmation names the participant and the consequence
    And Keep waiting has the focus
```

#### DL-06 — REWRITE — `deadlines_and_extensions.feature` — the late extension

Status: applied in this PR.

One scenario survives. The engine accepts an extension on an overdue turn
(`engine.rs:6021`). The other four duplicate A, D, or an unverified card state.

```gherkin
  @pending
  Scenario: The host extends a deadline that passed days ago
    Given a turn whose deadline passed six days ago
    When the host extends the deadline by six hours
    Then the new deadline is six hours from now
    And the round shows the new deadline
    And the overdue card closes
```

#### DL-07 — REWRITE — `deadlines_and_extensions.feature` — host adds a late file

Status: applied in this PR.

Three scenarios; the copy is shipped (`delivery.rs:509`).

```gherkin
  @pending
  Scenario: The host adds a late file and the round continues
    Given a claimed track whose deadline has passed
    And the overdue decision is open
    When the host adds a file for the participant
    Then the turn counts as submitted at the real time
    And the app marks the turn late and added by the host
    And the original deadline does not change
    And the overdue decision closes
    And the round can continue

  @pending
  Scenario: The host cannot add a file without a turn
    Given a participant with no claimed, overdue, or submitted turn
    When the host adds a file for the participant
    Then the app refuses with a plain reason
    And nothing changes

  @pending
  Scenario: The host add message states the deadline as a Discord timestamp
    Given the host adds a file for a participant with a deadline
    Then the direct message states the deadline as a Discord timestamp
    And the direct message offers to accept a newer file
```

#### DL-08 — REWRITE — `deadlines_and_extensions.feature` — reminders

Status: applied in this PR.

Four scenarios. The three-part sentence is split into three steps.

```gherkin
  @pending
  Scenario: Reminders follow the percentage ladder
    Given an assignment window of 24 hours
    When the window reaches 50 percent, 80 percent, and 95 percent
    Then the bot sends one reminder at each step
    And the bot sends the reminders in order
    And the bot sends no reminder twice
    And the bot sends a final prompt at the deadline
    And the bot sends each reminder as a separate message

  @pending
  Scenario: A clock jump delivers each missed reminder once
    Given a claimed track at 40 percent of its edit window
    When the clock jumps to 96 percent
    Then the bot sends the 50 percent reminder
    And the bot sends the 80 percent reminder
    And the bot sends the 95 percent reminder
    And the bot sends each reminder one time

  @pending
  Scenario: A progress reminder names the action
    Given a claimed track at 95 percent of its edit window
    When the reminder time arrives
    Then the bot sends one reminder
    And the reminder says to send the file here before the deadline
    And the reminder shows one deadline

  @pending
  Scenario: The claim reminder names both answers
    Given an open offer with a claim reminder
    When the reminder time arrives
    Then the bot sends one reminder
    And the reminder says to press Claim or Skip
    And the reminder shows one deadline
```

#### DL-09 — DROP — `deadlines_and_extensions.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `deadlines_and_extensions.feature:102`.

---

## `specs/features/fill_ins.feature`

#### FI-01 — REWRITE — `fill_ins.feature` — The host passes a stranded track unchanged

Status: applied in this PR.

A's added steps are shipped (`fill_in.rs`, `engine.rs:4119`). B dies: the pass
is behind a confirmation (row 44).

```gherkin
  Scenario: The host passes a stranded track unchanged
    Given a track with a stranded holder in an open round
    When the host passes the track unchanged
    Then the app stops any active fill-in chain
    And the app closes the fill-in decision
    And the app counts the turn as resolved
    And the track keeps no holder
    And the audit log records the pass
    And the next round can open when every turn is resolved
```

#### FI-02 — REWRITE — `fill_ins.feature` — The fill-in review explains a track that no one can take

Status: applied in this PR.

The "no pass" step is shipped (`FillInLauncher.tsx:614-615`). It is the
survivor of the empty-dialog pair (row 45).

```gherkin
  Scenario: The fill-in review explains a track that no one can take
    Given a stranded track
    And no person can take a fill-in turn
    When the host opens the fill-in review
    Then the review says that no one can take the track
    And the review offers an action that passes the track on unchanged
    And the review offers no pass when the turn cannot be passed
    And the review says what happens to the track after the action
```

#### FI-03 — REWRITE — `fill_ins.feature` — The host sets the fill-in due time

Status: applied in this PR.

D-069 and `DOMAIN.md:279` decide: the default is the later of the round deadline
and now plus the fill-in window (`fill_in.rs:344`). The proposal's "refuses a
due time before the round deadline" is not shipped; the shipped limit is the
14-day cap.

```gherkin
  Scenario: The host sets the fill-in due time
    Given an open round with a round deadline
    When the host appoints a fill-in without a due time
    Then the due time is the later of the round deadline and 24 hours from now
    When the host sets a due time in the past
    Then the app refuses the appointment
    When the host sets a due time after the round deadline
    And the fill-in claims the offer
    Then the due time stays as the host set it
    And the next round waits for the fill-in

  @pending
  Scenario: A fill-in due time more than 14 days away is refused
    Given an open round with a round deadline
    When the host sets the fill-in due time 15 days away
    Then the app refuses the appointment
```

#### FI-04 — REWRITE — `fill_ins.feature` — safe decisions

Status: applied in this PR.

Two survive. The third contradicts the deadline card (row 42) and the wrong
paths are gone. The empty review focuses Cancel and hides Pass
(`FillInLauncher.tsx:660-680`).

```gherkin
  @pending
  Scenario: The empty fill-in review does not pass on Enter
    Given a stranded track
    And no person can take a fill-in turn
    When the host opens the fill-in review
    And the host presses Enter
    Then the app does not pass the track
    And the review offers no pass action

  @pending
  Scenario: A pass of a stranded track needs a confirm
    Given a stranded track
    When the host chooses "Pass unchanged"
    Then the app asks the host to confirm the pass
    And the confirmation names the track and the consequence
    And the app passes the track only after Confirm
```

---

## `specs/features/async_queue.feature`

#### A-01 — DROP — `async_queue.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `async_queue.feature:275`, `:283`, and `:288`. The two wording
preferences are equal in meaning.

#### A-02 — DROP — `async_queue.feature`

Status: applied. The proposal is dropped; no spec text changed.

The target scenario does not exist. The nearest rule is
`join_and_seed.feature:308`, and it already says "claim cap".

#### A-03 — REWRITE — `async_queue.feature` — queue counts and wave times

Status: applied in this PR.

D-025 supports the third scenario. The exact string with the middle dot goes;
the shipped count is `ui/src/views/mission/phase.ts:240`.

```gherkin
  @pending
  Scenario: The async queue counts exposed, offered, and possible pairs
    Given an async event with 8 exposed pairs, 2 offered pairs, and 90 possible pairs
    When the host opens mission control
    Then the queue facts name the three counts
    And the possible count equals the exposed and offered pairs

  @pending
  Scenario: A late seed explains the extra claim
    Given an async event with one late seed
    When the host reads the late-seed decision
    Then the app says that the late joiner gets one extra claim
    And the app says that the late track gets a minimum editor quota

  @pending
  Scenario: The event facts name both wave times
    Given an async event with two release waves
    When the host opens mission control
    Then the app names the first wave time and the second wave time
    And the two times are two hours apart
```

---

## `specs/features/participation.feature`

#### P-01 — REWRITE — `participation.feature` — The status command offers to change the choices

Status: applied in this PR.

B wins: the shipped button is "Change limit" (`preferences.rs:378`). C
duplicates the close-state scenario.

```gherkin
  Scenario: The status command offers to change the choices
    Given a participant in a flexible classic event that is open for signups
    When the participant uses the status command
    Then the DM has a "Change limit" button and a "Change timezone" button
    When the participant presses "Change limit"
    Then the bot shows the claim cap picker
```

#### P-02 — REWRITE + RENAME — `participation.feature` — An old limit button

Status: applied. The scenario and its test comment are renamed in this PR.

The shipped button says "Change limit", so the current name is false.
**Rename needs approval**: the mapped test is
`crates/swap-engine/tests/participant_commands.rs:1361`.

```gherkin
  Scenario: An old limit button does nothing after the signups close
    Given a participant with a limit button from before the signups closed
    When the participant presses that button after the signups close
    Then the app does not change the claim cap
    And the bot says that the signups are closed
```

#### P-03 — DROP — `participation.feature`

Status: applied. The proposal is dropped; no spec text changed.

Applied at `participation.feature:61`. The residual steps are optional copy.

#### P-04 — REWRITE — `participation.feature` — the track card and the help text

Status: applied in this PR.

The card is shipped (`participant_commands.rs` track-card test). The help text
names no command (`HELP_TEXT`, `inbound.rs:2678`), so the help scenario belongs
to `ops.feature:63`, not here.

```gherkin
  @pending
  Scenario: A claim sends the persistent track card
    Given a participant with an open offer
    When the participant claims the offer
    Then the bot sends one track card
    And the card carries Extend, Pause, Leave, Title, and Step in
    And the card stays in the chat
```

Companion edit: `ops.feature:66` says the help text names the stepin command.
The mapped test asserts the opposite (`participant_commands.rs:212`: no `/swap`
text). Replace the step with `And the help text names no command`.

#### P-05 — REWRITE — `participation.feature` — status and pause

Status: applied in this PR.

Two survive. The picker scenarios are one behaviour with J-01 and die there
(row 15). The second status message replaces the first.

```gherkin
  @pending
  Scenario: The second status command edits the first status message
    Given a participant who used the status command
    When the participant uses the status command again
    Then the bot edits the first status message
    And the bot does not send a second status message

  @pending
  Scenario: The pause confirmation says an open offer survives
    Given a participant with an open offer
    When the participant pauses
    Then the bot confirms the pause
    And the confirmation says that the open offer is still theirs
    And the confirmation names the claim time
```

#### P-06 — DROP — `participation.feature`

Status: applied. The proposal is dropped; no spec text changed.

The tag change landed at `participation.feature:7`.

#### P-07 — KEEP-AS-IS — `participation.feature` — The host raises a claim cap during schedule review

Status: applied in this PR.

Correct and consistent. `EVENT_SETTINGS.md` records the host path.

```gherkin
  @pending
  Scenario: The host raises a claim cap during schedule review
    Given a classic event with a low claim cap
    And the roster is locked
    When the host generates a strict schedule
    Then the planner names the person and the required claim cap
    When the host raises the claim cap in Participants
    Then the schedule can be generated
    And the audit log shows Host as the actor
```

---

## `specs/features/scheduling.feature`

#### S-01 — REWRITE — `scheduling.feature` — The plan check refuses a lock with an invalid round

Status: applied in this PR.

A wins: it matches the shipped empty-cell confirm (`Planner.tsx:575`, `:619`).
Both keep the mapped name.

```gherkin
  Scenario: The plan check refuses a lock with an invalid round
    Given the host generated the schedule
    And a round of the plan leaves a cell empty
    When the host locks the schedule
    Then the app refuses the lock
    And the app names the round and the empty cell
    And the event stays in schedule review
    And the app tells the host to fill the cell or confirm that it stays empty
```

#### S-02 — REWRITE — `scheduling.feature` — empty cells and the lock

Status: applied in this PR.

Three survive. The status-chip string and the warning-above-matrix rule are
design gate (rows 26, 31).

```gherkin
  @pending
  Scenario: The planner refuses the lock while a cell is empty
    Given the host generated a flexible schedule with 2 empty cells
    When the host opens the schedule planner
    Then the planner shows 2 empty cells
    And Lock schedule is not available
    And the planner names each empty cell with its round and track
    And the planner shows the reason beside the plan actions

  @pending
  Scenario: The host confirms the empty cells before the lock
    Given the host generated a flexible schedule with 2 empty cells
    When the host chooses Lock with empty cells
    Then the app lists every empty cell
    And the app states that the turns do not happen
    When the host confirms the empty cells
    Then the app locks the schedule
    And the audit log records the empty cells that the host confirmed
    And the planner shows the empty cell count

  @pending
  Scenario: A committed schedule shows its empty cells
    Given a locked schedule with 2 empty cells
    When the host opens the schedule planner
    Then the planner shows the locked state with 2 empty cells
```

#### S-03 — REWRITE — `scheduling.feature` — the settings edits

Status: applied in this PR.

Six survive. The page-title scenario is UI copy for the design gate.

```gherkin
  @pending
  Scenario: Setup saves the current event
    Given an event in the draft state or the signup state
    And a change to the name, the mode, or the rounds
    When the host saves the setup
    Then the app writes the change to that event
    And the app creates no other event
    And the audit log has one entry for each changed field

  @pending
  Scenario: A schedule change clears the plan
    Given an event before the roster lock with a generated plan
    When the host changes a setting that shapes the schedule
    Then the app clears the plan
    And the app tells the host to generate the schedule again

  @pending
  Scenario: A locked event refuses a core setting
    Given an event after the roster lock
    When the host changes a setting that is not the round length or the quiet hours
    Then the app refuses the change with one sentence
    And the sentence names when the setting locked
    And the stored settings do not change
    And the audit log has no entry

  @pending
  Scenario: The round length changes after the lock
    Given an active event
    When the host changes the round length
    Then each round that is not open uses the new length
    And a round that is open keeps its deadline
    And the audit log has one entry for the round length
    And the audit log has one entry for the shifted planned deadlines

  @pending
  Scenario: A change cannot break stored data
    Given an event with seeded tracks, stored files, or a plan
    When the host lowers the rounds below the planned rounds
    Then the app refuses the change
    And the app keeps the stored settings

  @pending
  Scenario: A revealed event no longer changes
    Given a revealed event
    When the host opens event setup
    Then every setting is read-only
    And the page says that the settings no longer change
```

#### S-04 — DROP — `scheduling.feature`

Status: applied. The proposal is dropped; no spec text changed.

It restates `scheduling.feature:35` and `participation.feature:7`. Add one action
step to the infeasible-schedule scenario instead.

---

## `specs/features/core_invariants.feature`

#### C-01 — REWRITE — `core_invariants.feature` — A second add of the same file is refused

Status: applied in this PR.

The shipped rule is about the host add, not a participant resubmission
(`engine.rs:194`, `classic_flow.rs:6370`). Exact prose goes.

```gherkin
  @pending
  Scenario: A second add of the same file is refused
    Given the host added a file for a participant
    When the host adds the same file again
    Then the app refuses the second add
    And the app keeps the current version
    And the app sends no second receipt to the participant
```

The rival, `delivery.feature:22`, is about a participant resubmission with new
content, so it stays.

---

## `specs/features/anonymity.feature`

#### N-01 — DROP — `anonymity.feature`

Status: applied in this PR.

A mapping change, not a Gherkin change. Map the audio test to
`anonymity.feature:16` in the F-03 commit.

---

## New feature files

#### X-01 — REWRITE — `specs/features/handover.feature` — the handover sheet

Status: applied in this PR.

The behaviour ships (`src-tauri/src/handover_export.rs`). The CSV literal and the
1024-pixel width go; the sheet keeps one column order and UTC.

```gherkin
@v1 @ops
Feature: Handover sheet
  The host can save every track, round, holder, status, deadline, and file hash.
  An offline copy rebuilds the event.

  @pending
  Scenario: The host saves the sheet before the schedule is locked
    Given an event has five seeds and a committed schedule
    When the host saves the handover sheet
    Then the sheet has one row for each track and exchange round
    And every planned cell names its planned holder
    And the header names the event, the mode, the commitment, the schedule version, and the export time

  @pending
  Scenario: The host saves the sheet during the event
    Given a round is open with a claimed track
    When the holder submits a file
    Then the sheet row names the holder and the status submitted
    And the file hash equals the hash of the delivered file
    And the version count equals the delivered file version

  @pending
  Scenario: A gap and a fill-in are explicit rows
    Given the schedule has an empty cell
    And another person takes a stranded cell
    When the host saves the sheet
    Then the empty cell is a row with the status gap and no holder
    And the stranded cell is a row with a fill-in mark

  @pending
  Scenario: The sheet uses one column order
    When the host saves the sheet as a CSV file
    Then every row uses the same column order
    And every deadline is a UTC time
    And no locale changes a value

  @pending
  Scenario: The printable page has no script
    When the host saves the sheet as a printable page
    Then the page has a print stylesheet
    And the page has no script
    And the page repeats the table header on each printed page
```

#### X-02 — DROP — `specs/features/setup.feature`

Status: applied. The proposal is dropped; no spec text changed.

"The first run has one next step" duplicates O-10, and the first-run order is
recorded in no decision, so it cannot be approved as a rule yet (row 12).

#### X-03 — REWRITE — `specs/features/ux_guidance.feature` — guidance in every state

Status: applied in this PR.

Two survive. The other four exist under other names (`deadlines_and_extensions.feature:53`,
`host_ui.feature:100`, `:107`, `scheduling.feature:35`).

```gherkin
@v1 @delivery
Feature: Guidance in every state
  Every message and card tells the person what they can do next.

  @pending
  Scenario: A claim sends the track with the next step
    Given a participant who claims an offer
    When the bot sends the file
    Then the message names the track
    And the message tells the participant to edit the file and send it back
    And the message names the deadline

  @pending
  Scenario: A fill-in decision always has an action
    Given a fill-in decision with no eligible person
    When the host reads the decision card
    Then the card offers one action that passes the track unchanged
    And the card says what happens to the track after the action
```

#### X-04 — DROP — `specs/features/late_seeds.feature`

Status: applied. The proposal is dropped; no spec text changed.

`join_and_seed.feature:300` already owns the late-seed review. One scenario does
not justify a sixth feature file.

---

## (a) Entries the owner can approve with no risk

**56 entries**: 6 KEEP-AS-IS and 50 REWRITE. None needs a product decision, a
rename, or a code change; each text was checked against the shipped string or
the decision named in the entry.

KEEP-AS-IS (6): F-03, R-05, R-13, D-05, D-06, P-07.

REWRITE (50): O-01, O-02, O-06, O-07, O-08, O-09, O-10, O-11, O-13, H-07, H-09,
H-10, H-12, H-13, H-15, J-02, J-04, J-06, J-09, J-10, R-06, R-07, R-08, R-11,
F-04, F-05, F-06, D-01, D-04, D-07, DL-01, DL-04, DL-05, DL-06, DL-07, DL-08,
FI-01, FI-02, FI-03, FI-04, A-03, P-01, P-04, P-05, S-01, S-02, S-03, C-01,
X-01, X-03.

Four caveats inside that list, not blockers:

- **J-04** drops three proposed causes because the shipped refusal is one
  sentence for any cause except size, Ogg, and zip. Richer copy needs code.
- **F-05** uses one outline for the three pack pickers. If the owner dislikes
  outlines, split it into three scenarios.
- **S-02** avoids the exact status string on purpose; the design gate owns the
  chip wording.
- **O-08** carries a companion correction of `ops.feature:329`, whose `Given`
  is from before the roster lock. D-090 runs no check there.

## (b) Escalate, renames, and gaps

ESCALATE entries (3):

1. **F-01** — Does the spec lead the code for D-087, or wait for the D-087 PR?
2. **F-02** — Same question; keep only the "pack without a module" rule now.
3. **J-05** — Must the bot tell the host that a member's seed was refused?

Renames that need a one-line test comment change (4):

4. **H-08** — Approve `The join phase closes joining from its primary action`
   and change `ui/src/App.test.tsx:1057`?
5. **J-01** — Approve `The join DM states the maximum and offers a lower limit`
   and change `crates/swap-engine/tests/participant_commands.rs:803`?
6. **DL-02** — Approve `The deadline reminder carries one Extend button` and
   change `crates/swap-engine/tests/participant_commands.rs:1840`?
7. **P-02** — Approve `An old limit button does nothing after the signups close`
   and change `crates/swap-engine/tests/participant_commands.rs:1361`?

Two gaps found while checking the code (not editing decisions):

8. **D-094 and `/swap extend`** — D-094 says the command answers with the same
   confirmation, but `inbound.rs:1960` still offers the hour buttons. Fix the
   code, or change D-094? The spec text in DL-02 describes only the reminder.
9. **"bot key" and "bot token"** — the UI renders "bot key" (`BotSetup.tsx:960`,
   `Backups.tsx:578`); `DOMAIN.md:37` and every scenario say "bot token". Add a
   glossary row for "bot key", or change the UI copy? Until then the specs use
   the domain noun and quote labels as shipped.

## (c) Drop list and one-line reasons

| Entry | Reason |
|---|---|
| O-03 | Applied at `ops.feature:31` and mapped. |
| O-04 | Two channels ship; the proposal's owner note is in no decision. |
| O-05 | First half applied; the second half needs an undefined term and a test. |
| O-12 | A runbook; `scripts/app-smoke.sh` is the recorded command. |
| H-01 | Applied at `host_ui.feature:29`. |
| H-02 | Applied at `:39`; both proposals rename a mapped scenario. |
| H-03 | Applied at `:67`; same rule, two wordings. |
| H-04 | Applied at `:74`; the rename breaks `App.test.tsx:154`. |
| H-05 | Applied at `:14`. |
| H-06 | A layout clause on a correct step. |
| H-11 | Proven by the design gate (D-092, D-093). |
| H-14 | Contradicts `engine.rs:4119`; DL-04 owns the rule. |
| H-16 | The previews do not exist; the rest is design gate. |
| H-17 | Duplicates H-13 and `host_ui.feature:67`; UI nouns. |
| H-18 | Two numbering surfaces; design gate. |
| J-03 | Applied at `join_and_seed.feature:141`. |
| J-07 | Duplicate of H-09. |
| J-08 | Applied at `join_and_seed.feature:280-347`. |
| J-11 | Applied at `:280` and `:314`. |
| R-01 | Applied at `reveal.feature:126`. |
| R-02 | Current text matches the shipped lineage. |
| R-03 | Applied at `:31`. |
| R-04 | Applied at `:139` and `:149`. |
| R-09 | Already covered by `:39` and `:78`; the label ships. |
| R-10 | Duplicate of H-10, and it carries the false host-tools step. |
| R-12 | Contradicts R-05; the DM names no owner. |
| D-02 | Applied at `delivery.feature:109-121`. |
| D-03 | The current name is true; the rename breaks a mapping. |
| D-08 | Add the steps to `delivery.feature:38`. |
| D-09 | A copy rule with no test and no domain result. |
| DL-03 | Tied to hour buttons that D-094 retires. |
| DL-09 | Applied at `deadlines_and_extensions.feature:102`. |
| A-01 | Applied at `async_queue.feature:275-288`. |
| A-02 | The target scenario never existed. |
| P-03 | Applied at `participation.feature:61`. |
| P-06 | The tag change landed at `:7`. |
| S-04 | Restates `scheduling.feature:35` and `participation.feature:7`. |
| N-01 | A mapping change, not Gherkin. |
| X-02 | Duplicates O-10; no decision records the order. |
| X-04 | `join_and_seed.feature:300` owns it; no sixth feature file. |

---

## What happens on paste

- The paste commits change no behaviour. They change text and add `@pending`
  tags only.
- One commit per feature file, with the `// scenario:` comments for the
  scenarios it lands. Remove `@pending` only in that commit.
- The companion edits named in H-10, J-01, D-01, O-08, P-04, and the
  `async_queue.feature:11` fix land in the same commit as the scenario they
  correct.
- After the paste: `node scripts/trace-scenarios.mjs --check`,
  `node scripts/ste-lint.mjs`, and `scripts/requirements-check.sh`.
- This file records the decisions; it is not a substitute for the two
  independent reviewers that D-038 requires.

---

## Held entries (Phase 2)

These entries, or the named scenarios inside them, do **not** land yet. Nothing
is lost: the final text and the reason stay here.

| Entry | HOLD reason |
|---|---|
| F-01 | D-087 is accepted but not built. The spec waits for its code PR. |
| F-02 | Same. The pack-without-a-module rule landed through F-05. |
| J-05 | The owner decision on a host alert for a refused seed is open. |
| O-02 | Three scenarios have no shipped code: the code grant, a channel where the bot cannot post, and a fallback channel without private threads. |
| O-11 | The "event in every phase" scenario is a fixture chore; it waits for the fixture PR. |
| O-13 | The app has no per-backup delete. Incomplete backups stay until Delete all backups (`Backups.tsx:840-843`). |
| H-15 | No test can force a delay, so the second answer has no observable order. |

The nine future-milestone scenarios that MSW-190 proposed to defer stay in
their current feature files. This PR does not move them.
