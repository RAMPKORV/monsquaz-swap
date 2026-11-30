# Pending Gherkin proposals — one dossier for one approval pass

Status: dossier only. Nothing under `specs/features/` was edited.
Sources: 52 `*gherkin*` files in the review scratchpad, written by the review
campaign subagents. `specs/features/` never received them because a Gherkin
change needs two independent reviewers and then the owner (D-038,
`ai-rules/GHERKIN.md`).

How to read an entry:

- **APPLIED** — the current file already carries the proposed scenario or
  wording. Drop the proposal; the given `file:line` is the evidence.
- **CHANGED** — an existing scenario changes. `Current` and `Proposed` are
  quoted exactly.
- **NEW** — a scenario that no file owns today. The target file follows.
- **NO-OP** / **DROP** — the proposal asks for nothing, or for a deletion that
  has no target.
- **Flag** — one line, with the reason code:
  (i) contradicts `ai-rules/DECISIONS.md` or a `docs/EVENT_SETTINGS.md` row;
  (ii) two proposals contradict each other;
  (iii) an existing scenario already covers it (propose DELETE);
  (iv) the proposed name differs from a name that a test maps with
  `// scenario:` today, so a rename breaks `scripts/trace-scenarios.mjs`.
- **STE** — a mechanical violation of `ai-rules/STE.md` or
  `ai-rules/GHERKIN.md`. Marked, not fixed.

Baseline for the checks: `node scripts/trace-scenarios.mjs` reports
`370 total, 265 mapped, 105 pending, 0 exempt`, exit 0. The tree holds 342
`// scenario:` comments over 267 distinct names.

## Summary

| Measure | Count |
|---|---|
| Merged entries | 103 |
| Source proposal files folded in | 52 |
| ALREADY APPLIED (drop them) | 16 |
| NEW scenarios (no current text) | 57 |
| CHANGED scenarios | 28 |
| NO-OP / DROP | 2 |
| Entries that need a decision, reason (i) | 6 |
| Entries that need a decision, reason (ii) | 46 |
| Entries that need a decision, reason (iii) | 33 |
| Entries that need a decision, reason (iv) | 17 |
| Entries that need a decision, any reason | 63 |
| Entries clean of (i)–(iv) | 40 |
| Entries with an STE violation marked | 55 |

An entry can carry more than one reason, so the reason counts exceed 63.

By feature file:

| Feature file | Entries |
|---|---|
| `specs/features/ops.feature` | 13 |
| `specs/features/host_ui.feature` | 18 |
| `specs/features/join_and_seed.feature` | 11 |
| `specs/features/reveal.feature` | 13 |
| `specs/features/files.feature` | 6 |
| `specs/features/delivery.feature` | 9 |
| `specs/features/deadlines_and_extensions.feature` | 9 |
| `specs/features/fill_ins.feature` | 4 |
| `specs/features/async_queue.feature` | 3 |
| `specs/features/participation.feature` | 7 |
| `specs/features/scheduling.feature` | 4 |
| `specs/features/core_invariants.feature` | 1 |
| `specs/features/anonymity.feature` | 1 |
| A new feature file | 4 |

### Approve with no risk

These are new scenarios, in a file that exists, with no (i)–(iv) flag and no
STE mark. They can land in one commit with the `// scenario:` mapping in the
same PR:

- **F-03** `files.feature` — the audio scrub family (4 scenarios).
- **R-05** `reveal.feature` — the reveal DM family (3 scenarios).
- **R-13** `reveal.feature` — the package publish state.
- **D-05** `delivery.feature` — the blocked reveal DM.
- **D-06** `delivery.feature` — the repeated receipt.
- **P-05** `participation.feature` — status and pause (4 scenarios).
- **P-07** `participation.feature` — the host raises a claim cap.

That is 7 entries and 15 scenarios. Every other entry needs one of: a decision,
a merge with a rival proposal, a delete, or a test-mapping change.

The 16 ALREADY APPLIED entries can be dropped with no review at all. Twelve of
them are also clean of every flag: H-01, H-05, J-03, J-08, R-01, R-03, R-04,
D-02, DL-09, A-01, P-03, P-06.

### The three contradictions that block the most work

1. **The join DM claim-cap question has four rival replacements** (J-01), and
   one of them removes the question that `ai-rules/DOMAIN.md` and
   `docs/EVENT_SETTINGS.md` require.
2. **The extension buttons lose an hour button or keep them** (DL-02): three
   files change the same scenario in opposite directions.
3. **Stream-safe mode hides or keeps the host tools** (H-10, R-10): two files
   change the same two scenarios in opposite directions.

---

## `specs/features/ops.feature`

#### O-01 — CHANGED — `ops.feature` — The host completes the setup wizard
Sources: `botsetup-gherkin.txt` §1, `host-gherkin.txt` §1.
- Current: `And the host maps the channels and roles` / `And the bot sends a test direct message to the bot owner`
- Proposed A (`botsetup`): `And the host maps the channels` — the app maps no roles (`docs/SETUP.md`).
- Proposed B (`host-gherkin`): `And the bot sends a test direct message to the owner of the bot application`
- **Flag:** (ii) the two files name the test recipient two ways; only B changes
  that step, so A and B must be applied together or not at all.
- STE: none.

#### O-02 — NEW — `ops.feature` — bot-setup and saved-connection family (13 scenarios)
Sources: `botsetup-gherkin.txt` §3, `map-token-gherkin.md` 1–4.
Scenarios: `The app checks a pasted token without a button`, `The app names a
pasted client secret`, `The app stops when the invite requires a code grant`,
`The invite uses the application id and the needed permissions`, `The app finds
the server after the invite`, `The app refuses a channel where the bot cannot
post`, `The app refuses a fallback channel without private threads`, `The host
changes the channels without the token`, `The member picker needs the server
members intent`, `The host changes the server and channels with the stored
token`, `No bot token is stored on this computer`, `The host replaces the stored
bot token`, `A failed channel request does not ask for the stored token`.
- **Flag:** (ii) `botsetup` "The host changes the channels without the token"
  and `map-token` "The host changes the server and channels with the stored
  token" are one behaviour with two names. Merge to one. This entry also
  competes with O-04: it keeps two channels.
- **Flag:** (iv) none today; the tests named in both TODO lists carry no
  `// scenario:` comment.
- STE: "code grant", "intent", and "private thread" are Discord nouns, which
  `ai-rules/GHERKIN.md` allows only when the behaviour is about Discord. It is
  here. "long password" (`msw-238-gherkin.md` §1) is not a defined term.

#### O-03 — APPLIED — `ops.feature` — The host sends the test message to a server member
Sources: `host-gherkin.txt` §2, `botsetup-gherkin.txt` §4.
- Evidence: `specs/features/ops.feature:31` already holds the scenario, mapped at
  `ui/src/BotSetup.test.tsx:91`.
- Residual: `host-gherkin` writes `When the host selects Send to someone else /
  And the host selects a member of the server / And the host selects Send test`;
  the file says `When the host selects a member of the server as the test
  recipient`. `botsetup` §4 wants `Given a saved bot connection with the server
  members intent on`.
- **Flag:** (iii) the scenario exists. Apply only the two `Given`/`When`
  sharpenings, if the owner wants them.
- STE: none.

#### O-04 — NEW — `ops.feature` — one channel for both posts
Sources: `onechannel-gherkin.txt` §1.
Proposed: `Scenario: The host maps one channel for both posts` and `Scenario:
The app refuses a guild with no visible text channel`.
- **Flag:** (ii) the current row says the opposite:
  `specs/features/ops.feature:28` `And the app refuses the same channel twice`.
  The proposal calls that step "no separation step", which is wrong. One of the
  two must go. The proposal cites an owner note of 2026-11-29, but no entry in
  `ai-rules/DECISIONS.md` records it.
- STE: "guild" is a Discord noun; allowed here.

#### O-05 — CHANGED — `ops.feature` — crash after a send, both sides of the nonce window
Sources: `gherkin-batch2.txt` (second half).
- Current: `specs/features/ops.feature:86` `Scenario: A crash after a send does
  not duplicate the message` … `Then the app sends the message again / And the
  recipient gets the message one time`. This is the proposed first scenario,
  minus the word "nonce".
- Proposed new: `@pending Scenario: A crash longer than the nonce window can
  repeat a send` … `When the app restarts after the Discord nonce window`.
- **Flag:** none of (i)–(iv). The first half is applied; the second half is a
  new `@pending` scenario.
- STE: "nonce" is not in `ai-rules/DOMAIN.md`. The proposal says so itself.
  Define it, or the term breaks rule 13.

#### O-06 — CHANGED — `ops.feature` — The restore wizard warns about an old backup
Sources: `restore-gherkin.txt` §1, `MSW-249-scenarios.md`.
- Current (`ops.feature:220`): `And the app says that the bot finds each track
  that it sent after the backup before it sends again`
- Proposed A (`restore-gherkin`): `And the app says that the bot reads its own
  DMs before it sends again`
- Proposed B (`MSW-249`): `Given event data with 4 audit entries after the
  backup time` … `And the app says that the restore removes 4 audit entries
  after the backup` … and the current last step.
- **Flag:** (ii) A restates the current step in weaker words; B adds a second
  consequence. Only one can land.
- **Flag:** (iii) `restore-gherkin` quotes `And the app says that a participant
  can receive a track again`, which the file no longer says. That part is
  applied.
- STE: "4 audit entries" is a number without a unit problem; fine. B is a
  `Given` with a count, which `ai-rules/GHERKIN.md` allows.

#### O-07 — CHANGED — `ops.feature` — A restore check with a different bot account does not end
Sources: `restore-truth-gherkin.md` §1, `msw-233-gherkin.md`.
- Current (`ops.feature:263`): `Given a backup that belongs to another bot
  account` … `And the app tells the host to use the bot token from the backup`
- Proposed A (`msw-233`): `And the app tells the host to connect the same bot
  account` / `And the app offers "Paste a new token" in the same card` / `And
  the app says that a backup never holds the bot token`
- Proposed B (`restore-truth`): `And the app says that the check reads the bot's
  DMs` / `And the app says that the host must connect the same bot account as
  the backup` / `And the app says that backups never hold the bot token` / `And
  the app offers Reconnect bot and Send to the others`
- **Flag:** (ii) A and B change the same `Then` set, and both add the "backup
  never holds the token" sentence twice if merged naively.
- **Flag:** (iii) `restore-truth` quotes a `Given` the file does not have
  (`Given a restored active event`). The check is already mapped twice.
- STE: B's `And the app says that the check reads the bot's DMs` uses a
  possessive; rewrite as "the DMs of the bot".

#### O-08 — NEW — `ops.feature` — restore-check residuals (9 scenarios)
Sources: `restore-gherkin.txt` §2, `restore-truth-gherkin.md` §2, `msw-233-gherkin.md` (4).
Already in the file, do not add again: `A restore during an event reads the bot
DMs before the bot sends` (`ops.feature:229`), `A restore check that cannot read
Discord keeps sending paused` (`:239`), `The host sends to the others during a
restore check` (`:248`), `A restore check finds a turn in a round that the
backup does not have` (`:276`), `A restore check does not send a queued file a
second time` (`:285`).
Residual new text: `The host resumes sending without the restore check` (typed
`SEND WITHOUT CHECK`), `A restore before the roster lock needs no restore check`,
`The restore check shows the bot reads its DMs`, `The host reviews a turn that
needs a decision from the restore card`, `The restore check waits for the bot
token after a restore`, `The restore dialog keeps every action reachable`, `A
busy restore disables every action`, `The restore wizard refuses a backup from a
newer app`, `A failed restore offers its fix`.
- **Flag:** (ii) `SEND WITHOUT CHECK` contradicts the action the file already
  has: `The host sends to the others during a restore check` types nothing. Two
  escapes for one state.
- **Flag:** (iii) the five already-present scenarios above.
- STE: none.

#### O-09 — NEW — `ops.feature` — audit-log family (9 scenarios)
Sources: `lock-audit-gherkin.txt` §3, `carry-and-status-gherkin.md` (audit log
scenarios), `msw-241-gherkin.md` §5, `msw-248-gherkin.md` §4, `plan-truth-gherkin.md`.
Scenarios: `Every audit row shows what happened and why`, `An audit row opens
with the full reason and the change`, `Each audited action writes a subject and a
reason`, `The audit row opens the entry`, `The audit log shows a scroll cue and
skips empty labels`, `The event zone has one label`, `Audit prose writes a round
as words`, `The audit log stays readable at a narrow window`, `The audit log
names the person who acted`, `The audit export is off without an event`.
- **Flag:** (ii) `lock-audit` says `And every row shows a reason` and `And no row
  hides its reason in a tooltip`; `carry-and-status` says `And an entry without a
  reason shows no Reason label`. An audit row may not both always and never show
  a reason.
- **Flag:** (ii) `MSW-248` writes a round as `Round 3` in words; `msw-238` and
  others still show `R03`. Pick one; `ai-rules/DOMAIN.md` uses `R2..RN`.
- STE: "tooltip", "scroll cue", "chevron" are UI nouns that no current feature
  file uses (`grep -c` over `specs/features/` returns 0). `ai-rules/GHERKIN.md`
  bans them.

#### O-10 — NEW — `ops.feature` — setup readiness and first-run family (13 scenarios)
Sources: `setup-readiness-gherkin.txt` A–F, `MSW-232-gherkin.md`.
Includes `The setup review blocks an event that the bot cannot announce`, `The
setup review blocks an event without a server and channels`, `The starter pack
row is information, not a gate`, `A new event adds the pack after it is
created`, `The first-run card follows the missing setup step`, `The claim
reminder failure keeps one sentence`, `The release time uses the 24-hour form`,
`The editing rounds default has one name`, and `The first draft status is plain
text`.
- **Flag:** (ii) `setup-readiness` D numbers the first-run card `1, 2, and 3`;
  `r3-words-gherkin.md` §1 (H-18) numbers four phases `1 to 4`. One scale.
- **Flag:** (iii) `MSW-232` "The first run has one next step" restates
  `setup-readiness` B.
- STE: `The setup draft status is plain text` has no actor and no observable
  result. It describes a style, not a behaviour.

#### O-11 — CHANGED — `ops.feature` — first start and new install (7 scenarios)
Sources: `firstlaunch-gherkin.txt`, `no-event-gherkin.txt`.
- Current/applied: `The app waits on the first start until the event data is
  ready` (`host_ui.feature:119`) covers proposed "The app waits for the backend
  on the first start". `The host sees why Continue is not available without an
  event name` (`host_ui.feature:145`) covers "The host sees why Continue is off
  without an event name". `A new install uses the time zone of the computer` is
  a `Scenario Outline` at `host_ui.feature:154`.
- New: `The first start opens a new database without an error`, `A new install
  shows the first-run guidance`, `An event screen in a new install shows the
  create path`, `A palette destination in a new install shows the create path`,
  `The event screens open with an event in every phase`.
- **Flag:** (iii) the three current scenarios above. `firstlaunch` quotes them as
  absent.
- **Flag:** (ii) `firstlaunch` "A new install uses the time zone of the computer"
  is one scenario with one zone; the file has a 3-row outline. Two shapes for one
  behaviour.
- STE: "palette destination" and "command palette" are UI nouns.

#### O-12 — NEW — `ops.feature` — The installed-app smoke checks the built app
Source: `firstlaunch-gherkin.txt` §7.
- **Flag:** (iii) this is a runbook, not a behaviour. `scripts/app-smoke.sh`
  already is the recorded verification command (`AGENTS.md`, definition of done).
  Proposing it as Gherkin makes the trace gate demand a test for a shell script.
- STE: none.

#### O-13 — NEW — `ops.feature` — The host deletes an incomplete backup
Source: `MSW-249-scenarios.md`.
- **Flag:** none of (i)–(iv). `ai-rules/GHERKIN.md` asks for the unwanted path,
  and this is one.
- STE: "incomplete backup" is a new term. Define it or say "a backup without a
  backup record", which `ops.feature:185` already uses.

---

## `specs/features/host_ui.feature`

#### H-01 — APPLIED — `host_ui.feature` — The host decides an expired offer
Sources: `wave1-gherkin.txt` §1, `host-gherkin.txt` §3.
- Evidence: `host_ui.feature:29` `Scenario: The host decides an expired offer on
  the Next step card` already says `When the host opens mission control`, `And
  each choice shows its consequence`, `And the app does not open a dialog for the
  decision`.
- **Flag:** none. Drop both proposals. `wave1` quotes a `When the host opens the
  expiry decision` that no file has, so its `Current` is stale.
- STE: none.

#### H-02 — APPLIED — `host_ui.feature` — Dismiss all expired offers
Sources: `wave1-gherkin.txt` §2, `r3-words-gherkin.md` §2.
- Evidence: `host_ui.feature:39` `Scenario: The host dismisses all expired offers
  at once`.
- Proposed rename (`wave1`): `The host dismisses every expiry at once`.
- Proposed rename + step change (`r3-words`): `The host dismisses the listed
  expired offers at once` … `Then the count in Dismiss all expired offers equals
  the expired offers in the list`.
- **Flag:** (iv) the current name is mapped twice (`ui/src/Queue.test.tsx:142` and
  `crates/swap-engine/tests/async_expiry.rs:798`). A rename breaks both mappings
  and `scripts/trace-scenarios.mjs` fails until the tests change in the same PR.
- **Flag:** (ii) two new names for one scenario.
- STE: `Then the count in Dismiss all expired offers equals the expired offers in
  the list` is a passive comparison with no actor.

#### H-03 — APPLIED — `host_ui.feature` — The bot row agrees with the gateway
Sources: `host-gherkin.txt` §5.
- Evidence: `host_ui.feature:67`.
- Residual: proposed `And the row does not repeat the Reconnect bot action`; the
  file says `And the app shows only one Reconnect bot action`. Same rule, two
  wordings.
- **Flag:** none of (i)–(iv).
- STE: "row" is a UI noun; the current file already uses it here.

#### H-04 — APPLIED — `host_ui.feature` — the bot status control
Source: `host-gherkin.txt` §6.
- Evidence: `host_ui.feature:74` `Scenario: The bot status control shows only the
  bot state`, with `And the bot status control does not show the round`.
- Proposed name: `The status pill shows only the bot state`.
- **Flag:** (iv) the current name is mapped once (`ui/src/App.test.tsx:154`). The
  rename breaks it. Also `host-gherkin` writes `Given an active classic event in
  the third exchange round`; the file writes `with an open round`.
- STE: "status pill" is a UI noun, absent from every current feature file.

#### H-05 — APPLIED — `host_ui.feature` — The host sees the round numbering
Source: `host-gherkin.txt` §4.
- Evidence: `host_ui.feature:14` already says `Then the round grid shows R01 as
  the seed round`, `And the round grid shows R02 and R03 as exchange rounds`, `And
  the next call names the current round as Round 3`, `And the app collapses the
  planned rounds into one row`.
- **Flag:** none. Drop it.
- STE: none.

#### H-06 — CHANGED — `host_ui.feature` — The host sees one next call
Source: `host-gherkin.txt` §7.
- Current (`host_ui.feature:6`): `Then the app shows one expanded next call`
- Proposed: `Then the app shows one expanded next call above the round and seed
  cards`
- **Flag:** none of (i)–(iv). One step, mapped once.
- STE: "above the round and seed cards" is a layout clause, not a behaviour.

#### H-07 — NEW — `host_ui.feature` — row-menu activation (2 outlines)
Source: `menu-click-gherkin.txt`.
Proposed: `Scenario Outline: The host uses a participant row menu with a mouse`
and `… from the keyboard`, over a 5-row `Examples` table (`Ready/Pause`,
`Paused/Resume`, `Ready/Away dates`, `Ready/Mark as left`, `Left/Restore`).
- **Flag:** none of (i)–(iv). The 10 tests exist and carry no `// scenario:`.
- **Flag:** the file's own TODO says `Replace the scenario outline names and the
  "result" wording with the approved feature text` — so this text is a draft, not
  an approval candidate.
- STE: `Given an event where Noor has the status <status>` names a person, which
  no current scenario does. `ai-rules/GHERKIN.md` names the actor type, not a
  name.

#### H-08 — CHANGED — `host_ui.feature` — the join phase primary action (3 rival texts)
Sources: `msw-241-gherkin.md` §1/§2, `MSW-252-gherkin.md` §2/§4.
- Current (`host_ui.feature:80`): `Scenario: The join phase starts with the copy
  action` … `Then Copy join instructions is the primary action / And the roster
  lock action is secondary`
- Proposed A (`msw-241`): `Scenario: The join phase closes joining from its
  primary action` … `Then Close joining is the primary action` / `And the join
  card does not print the steps that the copy action sends`
- Proposed B (`MSW-252`): `Scenario: The join phase names one close action` …
  `Then Close joining is the only primary action` / `And the invite card offers
  Copy join instructions as a secondary action`
- Proposed C (`msw-241` §2): `Scenario: The join card prints the steps only
  without a copy action`
- **Flag:** (ii) A and B are one scenario with two names and two contradicting
  rules about printing the steps.
- **Flag:** (iv) the current name is mapped once (`ui/src/App.test.tsx:1057`). A
  rename breaks the trace gate until the comment changes in the same PR.
- STE: "Close joining" is not in `ai-rules/DOMAIN.md`; the glossary word is
  "roster lock". A new control name needs a glossary entry first.

#### H-09 — NEW — `host_ui.feature` — the join card state family (9 scenarios)
Sources: `phase-copy-gherkin.md` §1, `mission-truth-gherkin.md` §2–§5,
`msw-243-gherkin.md` §5, `MSW-252-gherkin.md` §4.
Includes `The join card follows the seed deadline` (`Then the join card shows
"Joining is closed"`), `The join card closes when every seed is in`, `The join
card stops the retry advice while the bot is online`, `A closed join card sells no
join`, `The app names a late seed only when one waits`, `The irreversible
late-seed choice is not the default`, `The join steps show while people can join`.
- **Flag:** (ii) `phase-copy` requires `Joining is closed` after the seed
  deadline; `MSW-252` requires `And the card does not say Joining is closed` for
  the same state (only `Close joining` holds).
- **Flag:** (ii) `mission-truth` §5 makes `Accept seed` the primary action;
  `safe-decisions-gherkin.txt` §3 makes `Cancel` the first choice and no choice
  the green primary. See H-12.
- **Flag:** (iii) `msw-243` §5 restates `mission-truth` §4.
- STE: "sells no join" is a metaphor (`STE.md` rule 10). "retry advice" is
  undefined.

#### H-10 — CHANGED — `host_ui.feature` — stream-safe mode and the host tools
Source: `reveal-and-overlap-gherkin.md` §1.
- Current (`host_ui.feature:86`): `Then stream-safe mode is on / And the app
  hides participant names / And the app hides the host tools`
- Proposed: `And the app keeps the host tools / And the app shows a role label in
  place of each name`
- **Flag:** (ii) `reveal.feature:87` says `And the presenter hides the host
  tools` too. The proposal flags the third step as an MSW-214 contradiction but
  changes only this file, so the two files would disagree.
- **Flag:** (iv) the current name is mapped once (`ui/src/App.test.tsx:756`).
- STE: none.

#### H-11 — NEW — `host_ui.feature` — saved connection and layout (3 scenarios)
Source: `reveal-and-overlap-gherkin.md` §4, §5.
Proposed: `The saved bot connection shows no second form`, `The wizard action bar
clears the last help line`, `A toast never covers the primary action`.
- **Flag:** (iii) the two layout scenarios are proven by `scripts/design-check.sh`
  (`fixed-overlay` fixtures). The proposal says so; adding them makes the trace
  gate demand tests for a design rule.
- STE: "toast", "action bar", "help line" are UI nouns.
- **Flag:** `640 by 400` is a pixel assertion in domain Gherkin.

#### H-12 — NEW — `host_ui.feature` — close action and rejected key (4 scenarios)
Source: `MSW-252-gherkin.md` §1, §3.
Proposed: `The bot card names the control inside it`, `A rejected bot key asks for
a new key`, `A decision card offers one close action`, `Close all closes the safe
expired offers`.
- **Flag:** (ii) `A decision card offers one close action` … `And the card offers
  no Cancel or Keep waiting action` contradicts `safe-decisions-gherkin.txt` §3
  `And the card offers "Cancel"` and `deadlines_and_extensions.feature:115` `And
  the host can keep waiting`.
- **Flag:** (ii) `Close all closes the safe expired offers` restates `The host
  dismisses all expired offers at once` (`host_ui.feature:39`) with a new verb.
- STE: "bot key" vs "bot token": `ai-rules/DOMAIN.md` and every current scenario
  say "bot token". A rename needs a glossary row.

#### H-13 — NEW — `host_ui.feature` — counts, plural, and duplicate sentences (8 scenarios)
Source: `truth-gherkin.txt`.
Proposed: `The host sees one bot state on every surface`, `The bot state names a
missing token`, `… a running bot`, `… a stopped bot`, `… the computer that holds
the lock`, `The mission pill knows the lock on first paint`, `Every host count
uses one plural rule`, `No host screen shows one sentence twice`.
- **Flag:** (iii) `The host sees one bot state on every surface` and the four
  "bot state names" scenarios restate `The bot row agrees with the gateway`
  (`host_ui.feature:67`) and `The bot status control shows only the bot state`
  (`:74`). Merge into one bot-state scenario, not five.
- STE: "No host screen shows one sentence twice" has no actor and no observable
  result; it is a copy-review rule, not a behaviour.

#### H-14 — NEW — `host_ui.feature` — stranded tracks and the next round (4 scenarios)
Source: `msw-253-gherkin.md` §1.
Proposed: `Mission control opens the next round when only stranded tracks
remain`, `The host opens the next round while stranded tracks remain`, `The first
round is Round 1`, `The exchange range is empty when no exchange round is
planned`.
- **Flag:** (ii) `The host opens the next round while stranded tracks remain` …
  `Then the app passes each stranded track unchanged` contradicts `finishable-
  gherkin.txt` B `And the round does not report complete … When the host passes
  the track unchanged`. One says the app passes automatically; the other says the
  host passes first.
- STE: `The first round is Round 1` is a tautology as a scenario name.

#### H-15 — NEW — `host_ui.feature` — A host action does not freeze the window
Source: `hardening-gherkin.txt` §8.
- **Flag:** none of (i)–(iv).
- STE: "window thread" and "away from the window thread" are implementation
  nouns. `ai-rules/GHERKIN.md` bans them. State the observable result instead
  ("the app answers another action before this one ends").

#### H-16 — NEW — `host_ui.feature` — roster, cap, and previews (7 scenarios)
Sources: `r3-words-gherkin.md` §5–§7, `carry-and-status-gherkin.md` (MSW-220).
Proposed: `The roster shows the derived claim cap`, `The host previews the join
instructions`, `The host reads the reveal post before publishing`, `The counts,
the filter, and the CSV use the status the roster shows`, `The roster labels stay
visible in a narrow window`, `The schedule change waits for a person`, `The
participant preview says what it is`.
- **Flag:** (ii) `The claim cap column shows at most 11` derives a cap from the
  rounds; `docs/EVENT_SETTINGS.md` says the join buttons start at the exchange
  rounds and the host can raise one cap, so a silent "at most 11" is a third rule.
- **Flag:** (iii) `The host filters the roster by status`, which
  `carry-and-status` quotes as current text, does not exist in any feature file.
  The proposal builds on phantom text.
- STE: "legend", "column", "CSV", "200 per cent" are UI or format nouns.

#### H-17 — NEW — `host_ui.feature` — mission card, phase line, badge, step strip (4 scenarios)
Source: `mission-truth-gherkin.md` §6–§8, §1.
Proposed: `The bot card and the pill show one bot state`, `The phase line names
only controls that are present`, `The Needs a call badge opens its item`, `The
step strip shows every label at 640 px`.
- **Flag:** (iii) `The bot card and the pill show one bot state` overlaps H-13
  and `host_ui.feature:67`. Three proposals now own one bot-state rule.
- STE: "badge", "step strip", "640 px" are UI nouns and a pixel assertion.

#### H-18 — NEW — `host_ui.feature` — The setup page shows one numbering system
Source: `r3-words-gherkin.md` §1.
- **Flag:** (ii) `setup-readiness-gherkin.txt` D asks for three numbered steps on
  the first-run card; this asks for four numbered phases on the setup page.
- STE: `Then the event rail numbers the four phases from 1 to 4` uses a UI noun
  ("rail").

---

## `specs/features/join_and_seed.feature`

#### J-01 — CHANGED — `join_and_seed.feature` — the join DM claim-cap question (4 rival texts)
Sources: `r3-join-gherkin.md`, `claim-cap-gherkin.txt` §1, `participant-
components-gherkin.txt` §1, `pack-and-cap-gherkin.md` §1.
- Current (`join_and_seed.feature:42`): `Scenario: The join DM asks for the claim
  cap and the timezone with buttons` … `Then the bot sends a DM with one button
  for each claim cap from the minimum to 20 / And the current claim cap is the
  primary button` …
- Proposed A (`r3-join`): `Scenario: The join does not ask for the claim cap` …
  `Then the bot does not ask how many tracks the person will edit` / `And the
  join message has one Change limit button`
- Proposed B (`claim-cap`): `Scenario: The join DM states the maximum and offers
  a lower limit` … `And the DM has no claim cap number button` … plus 9 further
  scenarios (`A member who presses nothing keeps the maximum`, `The lower limit
  menu lists only the caps that the event can use`, …).
- Proposed C (`participant-components`): `Scenario: The join DM asks nothing
  mandatory` … `And the DM has no timezone question`.
- Proposed D (`pack-and-cap`): keeps the current name, changes one step to `Then
  the bot offers each claim cap from the minimum to the lower of the rounds and
  20`.
- **Flag:** (i) A and C remove the cap question. `ai-rules/DOMAIN.md:27` says
  "Classic: the participant sets it with `/swap join`", and
  `docs/EVENT_SETTINGS.md` (Participation rules) says "The join buttons start at
  the exchange rounds". D-025 sets the claim window, not the cap, so the cap
  question is a glossary and settings contract, not a UI choice.
- **Flag:** (ii) four texts, one scenario, and A/C contradict B/D outright.
- **Flag:** (iv) the current name is mapped once
  (`crates/swap-engine/tests/participant_commands.rs:804`). Any rename breaks the
  gate. `r3-join` says so and also asks to move the Z3 scenario `S-JOIN-CLAIM-
  CAP`, which makes this a `scripts/requirements-check.sh` change too.
- STE: B's `And the menu does not list the maximum` names a UI control, not a
  behaviour.

#### J-02 — CHANGED — `join_and_seed.feature` — Signup collects scheduling inputs
Source: `no-options-gherkin.txt` §1.
- Current (`join_and_seed.feature:37`): `Scenario: Signup collects scheduling
  inputs / Given a guild member who joins / Then the app records optional away
  dates / And the app records notification preferences`
- Proposed: `Given a guild member who joins / Then the app records the member's
  timezone / And the app records the maximum handoff budget / …` and, in the
  same breath, "keep the @pending one for away dates and notification
  preferences".
- **Flag:** (ii) it puts the timezone and the "handoff budget" in this `@pending`
  scenario, while J-01 C removes the timezone question and `ai-rules/DOMAIN.md`
  bans "handoff budget" ("Do not say handoff cap or handoff budget").
- **Flag:** (iii) `no-options` quotes a `Current` block the file does not have.
- STE: "handoff budget" is a banned synonym for "claim cap".

#### J-03 — APPLIED — `join_and_seed.feature` — The warning states every consequence
Source: `bot-gherkin.txt` §2.
- Evidence: `join_and_seed.feature:141` already says `And the warning states that
  a held track moves on unchanged`, `… the seed and the credits … stay`, `… only
  the host can ask the participant back`, `And the warning states the 15-minute
  confirm window`.
- **Flag:** none. Drop it. `bot-gherkin` says "NOT CHANGED IN CODE", which is
  correct, and the file already carries the shorter text.
- STE: none.

#### J-04 — NEW — `join_and_seed.feature` — A refused seed names the reason and the fix (7 scenarios, 1 name)
Source: `claim-cap-gherkin.txt` §3.
- **Flag:** (ii) the file gives seven different scenarios the **same** name
  (`A refused seed names the reason and the fix`). `ai-rules/GHERKIN.md` says
  "Scenario names must be unique across `specs/features/`", and
  `scripts/trace-scenarios.mjs` fails on a duplicate name. This text cannot land
  as written, even if the owner likes every case.
- **Flag:** none of (i), (iii), (iv).
- STE: none in the steps; the name is the problem.

#### J-05 — NEW — `join_and_seed.feature` — The host learns about a refused seed
Source: `claim-cap-gherkin.txt` §3 (last scenario).
- **Flag:** none of (i)–(iv).
- STE: `And the alert repeats the exact reason that the member read` asserts
  exact prose. `ai-rules/GHERKIN.md` says "Never assert on exact DM prose". Say
  "the same reason" instead.

#### J-06 — NEW — `join_and_seed.feature` — pack ordering and the starter pack DM (4 scenarios)
Sources: `msw-225-gherkin.md` §7, `pack-and-cap-gherkin.md` §3, §4.
Proposed: `A join with a pack asks for the seed in the pack message`, `A seed
cancels a queued seed ask`, `The starter pack names the steps and the format`, `A
reconnect does not send the starter pack twice`.
- **Flag:** none of (i)–(iv).
- STE: `And the DM lists three steps: open the zip, export the track, send that
  one file` is one instruction with three actions. `STE.md` rule 6 splits it.

#### J-07 — NEW — `join_and_seed.feature` — late seed copy (2 scenarios)
Source: `mission-truth-gherkin.md` §4, §5.
Proposed: `The app names a late seed only when one waits`, `The app names no late
seed when none waits`, `The irreversible late-seed choice is not the default`.
- **Flag:** (iii) H-09 already carries the same three; merge there.
- STE: none.

#### J-08 — APPLIED — `join_and_seed.feature` — late async seeds (10 scenarios)
Source: `ports-gherkin.txt` §6–§17.
- Evidence: `A no-pack event opens without a pack` (`:280`), `The starter pack
  type controls the seed round` (`:287`), `A reference track event asks for the
  style, not the audio` (`:294`), `A late async seed waits for host review`
  (`:300`), `The late track gets a minimum editor quota` (`:308`), `Two late seeds
  never share a track code` (`:314`), `A late seed is refused when the claim
  capacity is full` (`:320`), `A paused or cooling-down participant does not
  count for the late track` (`:329`), `The roster lock waits for late seed
  decisions` (`:335`), `The reveal waits for late seed decisions` (`:341`), `Late
  async seeds can be disabled` (`:347`).
- **Flag:** none. Drop the set. Two steps differ from the current text and are
  the only residual: `ports` §10 `And the host sees the extra claim for the late
  joiner` (the file has it at `:312` under a different scenario) and §15 `And the
  host must decide the late seed first` (the file says `And the app tells the
  host to accept or reject the late seed first`).
- STE: none.

#### J-09 — NEW — `join_and_seed.feature` — join and picker bounds (2 scenarios)
Source: `pack-and-cap-gherkin.md` §2.
- **Flag:** (ii) `claim-cap` J-01 B offers `a select menu of the caps 1 to 7`;
  this offers `1 to 12` for a 12-round event and `4 and no lower value` for a
  strict event. Both cannot be the join menu.
- STE: none.

#### J-10 — NEW — `join_and_seed.feature` — timezone from the status message
Source: `participant-components-gherkin.txt` §3.
- **Flag:** none of (i)–(iv). The current timezone scenario
  (`join_and_seed.feature:51`) stays.
- STE: `And the bot edits the same DM` — "DM" is an abbreviation with no
  glossary row; the file already uses it, so this is consistent, not new debt.

#### J-11 — NEW — `join_and_seed.feature` — A no-pack event, two seeds, one track code
Source: `ports-gherkin.txt` §6/§12 (residual wording only).
- **Flag:** (iii) applied at `:280` and `:314`.
- STE: none.

---

## `specs/features/reveal.feature`

#### R-01 — APPLIED — `reveal.feature` — The reveal publishes the verification file
Source: `ports-gherkin.txt` §1.
- Evidence: `reveal.feature:126` already says `Then the reveal post includes the
  verification file / And the album package includes the same verification file`.
- **Flag:** none. Drop it. `ports` §4 also says "duplicate of 1; recommend NOT
  adding", which is correct.
- STE: none.

#### R-02 — CHANGED — `reveal.feature` — Skips show as anonymous gaps by default
Source: `bot-gherkin.txt` §3.
- Current (`reveal.feature:47`): `Then the lineage shows a "no edit" gap / And the
  gap does not name the person who skipped`
- Proposed: `Then the public reveal post does not show the skipped turn / And the
  post does not name the person who skipped`
- **Flag:** (ii) `anonymity.feature:71` says `Then the skip appears as an
  anonymous gap by default`, and `reveal.feature:50` says the lineage keeps the
  gap. The proposal deletes the gap from the post while the spec keeps it in the
  lineage. Those are different surfaces, so say which one and keep both.
- **Flag:** (iii) the current scenario is `@pending` and unmapped, so nothing
  breaks; the contradiction is with the other feature file, not with a test.
- STE: none.

#### R-03 — APPLIED — `reveal.feature` — Credits show the full history
Source: `bot-gherkin.txt` §4.
- Evidence: `reveal.feature:31` already says `And the credits mark each fill-in
  turn with "stepped in"` and `And the public reveal post lists the editors in
  round order without round numbers`.
- **Flag:** none. Drop it.
- STE: none.

#### R-04 — APPLIED — `reveal.feature` — the previous submitter and the title form
Sources: `bot-gherkin.txt` §1, `no-options-gherkin.txt` §3.
- Evidence: `reveal.feature:139` says `And the bot asks the previous submitter for
  the title with the track code` (no round), `And the DM has a "Name the track"
  button`, `And the title command shows one button for each track that waits for a
  title from that person`; `reveal.feature:149` holds `The title button opens a
  form with one field`.
- Residual: `no-options` writes `When the participant sends the form two times`;
  the file writes `with the same title`.
- **Flag:** none of (i)–(iv). `no-options` quotes a `Current` block with a step
  the file no longer has.
- STE: none.

#### R-05 — NEW — `reveal.feature` — the reveal DM family (3 scenarios)
Source: `reveal-dm-gherkin.txt` §1–§3.
Proposed: `Each participant gets the reveal and their own credits in a DM`, `A
second publish sends no second reveal DM`, `A person who left gets no reveal DM`.
- **Flag:** none of (i)–(iv). The behaviour has a test today
  (`the_reveal_dms_each_participant_their_credits_once`) but no scenario.
- **Flag:** the DM text must not name another participant. R-12 (below) breaks
  that rule; keep R-05 as the owner of the rule.
- STE: none. No exact prose is asserted.

#### R-06 — NEW — `reveal.feature` — untitled tracks (3 rival texts)
Sources: `pack-and-cap-gherkin.md` §6, `msw-254-gherkin.md` §1,
`MSW-234-gherkin.md` §3.
Proposed A (`pack-and-cap`): `The host sees untitled tracks before the reveal`.
Proposed B (`msw-254`): `The publish dialog names an untitled track in place` …
`Then the publish dialog says "4 tracks have no title"`.
Proposed C (`MSW-234`): `Publishing warns about untitled tracks`.
- **Flag:** (ii) three names and three interaction models for one state.
  `msw-254` also claims a `Current` scenario `The host sees untitled tracks before
  the publish` that no feature file holds.
- **Flag:** (iii) A restates the count that C states; B adds the in-place naming.
- STE: B asserts exact prose (`"4 tracks have no title"`). `Gherkin.md` forbids
  it; use the decision, not the sentence.

#### R-07 — NEW — `reveal.feature` — one publish dialog (2 scenarios)
Source: `msw-254-gherkin.md` §2.
- **Flag:** (ii) the proposal quotes a `Current` for `Mission control leads to the
  reveal after the last round` that differs from `host_ui.feature:107` (the file
  has no "short confirm" step). The `Current` block is invented.
- **Flag:** (iii) `A pending turn stops the publish from either entry point`
  restates `The reveal is refused while work is pending` (`reveal.feature:15`).
  Merge, do not add.
- STE: `Then the app reports "Reveal published to the reveal channel."` asserts
  exact prose.

#### R-08 — NEW — `reveal.feature` — The reveal ZIP toast names the file
Source: `msw-254-gherkin.md` §3.
- **Flag:** none of (i)–(iv).
- STE: `Then the app reports "Reveal ZIP saved as monsquaz-reveal.zip in
  Downloads."` is exact prose; and "toast" is a UI noun.

#### R-09 — NEW — `reveal.feature` — The host adds a note as the host
Source: `reveal-and-overlap-gherkin.md` §3.
- **Flag:** (iii) `reveal.feature:78` already has `@pending The host records a
  comment before the reveal`, and `:39` has `Comments are published with
  attribution`. The only new idea is the author label `Host`.
- STE: none.

#### R-10 — CHANGED — `reveal.feature` — Stream-safe mode keeps the host tools
Source: `reveal-and-overlap-gherkin.md` §2.
- Current (`reveal.feature:87`): `Then the presenter shows role labels instead of
  names / And the presenter hides the host tools / And the album, credits,
  comments, and audio stay visible`
- Proposed: `And the presenter keeps the host tools`
- **Flag:** (ii) H-10 changes the same rule in `host_ui.feature`. Both files, or
  neither.
- STE: none.

#### R-11 — CHANGED — `reveal.feature` — The reveal names the exact blocking turn
Sources: `finishable-gherkin.txt` C, `msw-241-gherkin.md` §3,
`msw-238-gherkin.md` §4.
- Current (`reveal.feature:15`): `Scenario: The reveal is refused while work is
  pending` … `Then the app refuses the reveal / And the app lists the blocking
  assignments / And the host can resolve or explicitly mark each gap`
- Proposed A (`finishable`): `Scenario: The reveal names the exact blocking turn`
  … `And the app offers one link that opens that turn in mission control`, plus
  `A resolved round with no open turn lets the reveal publish`.
- Proposed B (`msw-241`): `Every publish blocker has its own action`.
- Proposed C (`msw-238`): `The reveal names each blocker in one line` … `Then each
  blocker states the round, the title, and the missing file`.
- **Flag:** (iv) the current name is mapped once
  (`crates/swap-engine/tests/classic_flow.rs:491`). The rename in A breaks it; B and
  C keep it.
- **Flag:** (ii) A, B, and C are three layouts of one blocker list.
- STE: C's `And the track code is secondary to the title` has no observable
  result.

#### R-12 — NEW — `reveal.feature` — The reveal DM names the title and the seed owner
Source: `pack-and-cap-gherkin.md` §7.
- **Flag:** (ii) R-05 says `And the DM names no other participant`; this says
  `And the DM names the seed owner of each track`. The reveal DM cannot both hide
  and name the seed owner. The owner must pick, and D-006 (anonymity ends at the
  reveal) lets the DM name the owner only after the reveal.
- STE: none.

#### R-13 — NEW — `reveal.feature` — The reveal reports the package publish state
Source: `msw-243-gherkin.md` §6.
- **Flag:** none of (i)–(iv).
- STE: none.

---

## `specs/features/files.feature`

#### F-01 — CHANGED — `files.feature` — The allowlist blocks a forbidden type
Sources: `audio-gherkin.txt` §4, `format-gherkin.txt` §1.
- Current (`files.feature:7`): `Scenario: The allowlist blocks a forbidden type`
  / `Given an event whose allowlist contains modules, audio, and zip`
- Proposed A (`audio`): `Given an event whose allowlist contains modules and
  audio` — `docs/EVENT_SETTINGS.md` §6 defaults to "Modules, audio" and says a
  zip is only for the starter pack.
- Proposed B (`format`): `Scenario: The track format blocks a forbidden type` /
  `Given an event whose track format is IT` / `And the bot names the track format`
- **Flag:** (ii) A edits the `Given`; B renames the scenario and replaces the
  `Given` with a format rule. `format` cites D-087, which is not an entry in
  `ai-rules/DECISIONS.md` (the log runs to D-090 and skips D-087). Verify the
  decision before the rename.
- **Flag:** (iv) the scenario is `@pending` and unmapped
  (`grep -c` over the 267 mapped names returns 0), so a rename costs nothing
  today. Say so in the PR.
- STE: none.

#### F-02 — NEW — `files.feature` — track format family (8 scenarios)
Source: `format-gherkin.txt` §NEW.
Scenarios: `The template starter file sets the track format`, `A starter pack
without a module template is refused`, `A seed in another format is refused with
the track format`, `Setup asks for one track format without a template`, `Several
seed formats keep the format of each seed`, `Participant copy names the track
format`, `The Round 1 post names the track format`, `An old event keeps its saved
file types`.
- **Flag:** (iii) `A seed in another format is refused with the track format`
  restates `A format change is refused` (`files.feature:15`) and the `format`
  file says that scenario "stays as written". Keep one.
- **Flag:** (ii) `F-05` `A template pack zip needs one module` and this file's `A
  starter pack without a module template is refused` are one rule with two names.
- **Flag:** (i) the whole family depends on D-087, which is not in the decision
  log.
- STE: none. The steps are short and active.

#### F-03 — NEW — `files.feature` — audio scrub family (4 scenarios)
Source: `audio-gherkin.txt` §1, §2, §2b, §3.
Proposed: `Audio tags are removed before delivery`, `An Ogg file is refused`, `A
zip seed or edit is refused`, `An audio file with an unknown layout is refused`.
- **Flag:** none of (i)–(iv). `docs/EVENT_SETTINGS.md` §6 already requires all
  four rules, and `files.feature` has no scenario for any of them.
- STE: clean. Short steps, active voice, no UI nouns, no exact prose.

#### F-04 — NEW — `files.feature` — audio tool family (4 scenarios)
Sources: `openmpt-gherkin.txt` §1–§4, `msw-241-gherkin.md` §8.
Proposed: `The bot starts without the audio tool`, `The bundled audio tool wins
over PATH`, `The preview panel explains a missing audio tool`, `A clean install
previews a module`.
- **Flag:** (iii) `msw-241` §8 `A missing audio tool is a capability` restates
  scenario 3. Merge there.
- STE: `Then the panel says "Install openmpt123 (or use the bundled copy) for
  preview"` asserts exact prose, and a parenthesis is not STE. State the
  capability, not the sentence.

#### F-05 — NEW — `files.feature` — pack upload errors (13 scenarios)
Source: `pack-error-gherkin.txt`.
- **Flag:** (ii) inside one file: `The pack stays locked after the seed round
  opens` and `A pack cannot change after the seed round opens` are one rule.
- **Flag:** (ii) `The file picker offers only what the pack type accepts` states
  which kinds each type takes; `format` F-02 states the format rule differently.
- **Flag:** (iii) `A seed round action names the cause and the fix` is copy, not
  behaviour, and `pack-error` starts by quoting a duplicated banner sentence that
  the UI already fixed.
- STE: "7z" is an undefined term; "banner" is a UI noun.

#### F-06 — NEW — `files.feature` — The host adds a file for a participant
Source: `host-submit-gherkin.txt`.
- **Flag:** none of (i)–(iv).
- **Flag:** the same file claims `core_invariants.feature` holds `Scenario: A
  second sender does not submit twice`. It does not. See C-01.
- STE: `Then the file goes through the same intake as a participant upload` is
  passive with no actor. Name the app.

---

## `specs/features/delivery.feature`

#### D-01 — CHANGED — `delivery.feature` — the offer DM (3 rival texts)
Sources: `msw-235-gherkin.txt` §1, `msw-225-gherkin.md` §1, `participant-
components-gherkin.txt` §4.
- Current (`delivery.feature:85`): `Scenario: An offer DM carries buttons for that
  offer` … `Then the DM carries a Claim button, a Skip button, and a Leave button
  / And the Claim button claims only that offer`
- Proposed A (`msw-235`): `Scenario: An offer DM asks for one decision` … `Then
  the DM has one line / And the line has no track code` … `And the DM carries a
  Claim button, a Skip button, a "What happens?" button, and a Leave button`
- Proposed B (`msw-225`): `Scenario: An offer DM states the commitment and the
  privacy` … `And the DM says that no other participant can see the track`
- Proposed C (`participant-components`): keeps the name, adds `And the DM says
  that Skip counts the track as seen`.
- **Flag:** (ii) A removes the track code and the Skip cost from the offer; C adds
  the Skip cost to the offer. Opposite.
- **Flag:** (i) A's `And the line has no track code` contradicts
  `async_queue.feature:11` `Then the participant receives the track code and the
  claim deadline`.
- **Flag:** (iv) the current name is mapped once
  (`crates/swap-engine/tests/leave.rs:675`). A and B rename it; C does not.
- STE: A's `And the line has no track code` describes a layout, not a behaviour.
  B's `Only you can see this track` is flagged in `msw-225` itself as an open
  question against the host mapping.

#### D-02 — APPLIED — `delivery.feature` — claim and skip commands
Source: `bot-gherkin.txt` §5.
- Evidence: `delivery.feature:109` `The claim command acts on the open offer`,
  `:115` `The skip command acts on the turn that the participant holds`, `:121`
  `A claim or skip command without an open turn says so`.
- **Flag:** none. Drop it.
- STE: none.

#### D-03 — CHANGED — `delivery.feature` — the ephemeral answer before the DM
Source: `participant-components-gherkin.txt` §4.
- Current (`delivery.feature:97`): `Scenario: A Claim, Skip, or extension button
  gets one ephemeral answer before the DM` … `Given an active participant with an
  offer or a claimed track`
- Proposed: `Scenario: A Claim or Skip button gets one ephemeral answer before the
  DM` … `Given an active participant with an offer` / `And the app does the work
  after the answer`
- **Flag:** (iv) the current name is mapped once
  (`crates/swap-engine/tests/classic_flow.rs:5932`). The rename drops "extension"
  from the mapping.
- **Flag:** (ii) `deadlines_and_extensions.feature:169` still proves the
  extension-button case through the old name.
- STE: none.

#### D-04 — NEW — `delivery.feature` — An old offer button changes nothing
Source: `participant-components-gherkin.txt` §4.
- **Flag:** none of (i)–(iv).
- STE: `And the bot answers "That offer ended; nothing changed."` asserts exact
  prose. State the effect.

#### D-05 — NEW — `delivery.feature` — A blocked reveal DM uses a private thread
Source: `reveal-dm-gherkin.txt` §4.
- **Flag:** none of (i)–(iv). It is a second path beside `A blocked DM uses a
  private thread` (`delivery.feature:30`), not a duplicate.
- STE: none.

#### D-06 — NEW — `delivery.feature` — A repeated receipt is one message
Source: `msw-253-gherkin.md` §3.
- **Flag:** none of (i)–(iv).
- STE: none.

#### D-07 — NEW — `delivery.feature` — late receipts (2 scenarios)
Source: `msw-225-gherkin.md` §2.
- **Flag:** (iii) `A late refused file says the deadline passed` restates
  `deadlines_and_extensions.feature:134` `A late file with no host decision is
  refused one time`. Keep the accepted-file case only.
- STE: none.

#### D-08 — NEW — `delivery.feature` — skip receipt (2 scenarios)
Source: `msw-225-gherkin.md` §4.
- **Flag:** (iii) `A skip receipt says what happens next` extends
  `delivery.feature:38` `A participant skips after claiming`, which is `@pending`.
  Add the steps there instead of a second scenario.
- STE: none.

#### D-09 — NEW — `delivery.feature` — Bot copy has one deadline and no repeated sentence
Source: `msw-225-gherkin.md` §8.
- **Flag:** none of (i)–(iv). It needs a home; `delivery.feature` has no
  cross-cutting copy rule today.
- STE: `Given any message that the bot sends to a participant` is not a state a
  test can set. Bound it ("a bot message that names a deadline").

---

## `specs/features/deadlines_and_extensions.feature`

#### DL-01 — CHANGED — `deadlines_and_extensions.feature` — the outage alert step
Source: `phase-copy-gherkin.md` §2.
- Current (`:152`): `And the alert tells the host that a person who ran the join
  command during the outage must run it again`
- Proposed: `And the alert names the outage window for the join command / And the
  alert offers one action that the bot posts as the re-join note`
- **Flag:** none of (i)–(iv). D-054 (outage recovery) says the note names the
  window, so the proposal follows the decision.
- STE: "re-join note" is not a glossary term; "join command" is.

#### DL-02 — CHANGED — `deadlines_and_extensions.feature` — extension buttons (3 rival texts)
Sources: `msw-235-gherkin.txt` §2, `no-options-gherkin.txt` §4,
`participant-components-gherkin.txt` §5.
- Current (`:164`): `Scenario: The extension hours are buttons` … `Then the DM
  has the allowed buttons among "1 more hour", "6 more hours", and "12 more
  hours"`
- Proposed A (`msw-235`): `Scenario: The deadline reminder carries an Extend
  button` … `Then the DM carries an Extend button and a Leave button / And the DM
  has no hour button`, plus `The Extend button asks before it sends a request`.
- Proposed B (`no-options`): `Then the DM has the buttons "1 more hour", "6 more
  hours", and "12 more hours"` plus an extend-command path.
- Proposed C (`participant-components`): keeps the hours, adds `When the
  participant presses "1 more hour" / Then the bot edits the reminder DM with the
  new due time`.
- **Flag:** (ii) A deletes the hour buttons that B and C keep. This is the
  sharpest contradiction in the set.
- **Flag:** (iv) the current name is mapped once; A renames it.
- **Flag:** (i) A's confirm step contradicts `:169` `A double press of an
  extension button is one request`, which the file proves today.
- STE: "Extend" as a bare control name is a UI label; `:167` already quotes the
  hour labels, so the file accepts this style.

#### DL-03 — CHANGED — `deadlines_and_extensions.feature` — The first extension auto-approves up to 6 hours
Source: `no-options-gherkin.txt` §4.
- Current (`:80`): `When the participant requests a 6-hour extension`
- Proposed: `When the participant presses "6 more hours"`
- **Flag:** none of (i)–(iv) on its own; it depends on DL-02 keeping the hour
  buttons.
- STE: none.

#### DL-04 — CHANGED — `deadlines_and_extensions.feature` — A round with an unresolved turn does not close
Source: `finishable-gherkin.txt` B.
- Current (`:19`): `@pending Scenario: The host opens at most one round at a time`
  … `Then the app refuses the open / And the host must resolve the active
  assignment first`
- Proposed: `Scenario: A round with an unresolved turn does not close` … `And the
  app names the round and the track of the blocking turn` … `When the host passes
  the track unchanged or a fill-in submits / Then the round has no unresolved
  turn`
- **Flag:** (iv) the current scenario is `@pending` and unmapped (`grep` returns
  0), so the rename is free. Say so, and the proposal's own TODO already asks to
  remove the tag.
- **Flag:** (ii) H-14 says the app passes stranded tracks automatically on
  `Open round`; this says the host passes them first.
- STE: `When the host passes the track unchanged or a fill-in submits` is two
  actions in one `When`. Split it.

#### DL-05 — CHANGED — `deadlines_and_extensions.feature` — the deadline decision card (2 rival texts)
Sources: `r3-words-gherkin.md` §3, `msw-238-gherkin.md` §3.
- Current (`:110`): `@pending Scenario: The deadline decision card offers clear
  actions` … `And marking the turn missed records the pair as seen`
- Proposed A (`r3-words`): adds `When the host marks the turn missed / Then the
  app asks the host to confirm / And the confirmation names the participant and
  the consequence / And Keep waiting has the focus`.
- Proposed B (`msw-238`): `Scenario: The host confirms a missed turn` … `Then the
  app asks "Mark the turn missed?"` … `And the safe choice has the focus`.
- **Flag:** (ii) two names and two copies for one confirmation.
- **Flag:** (iii) `safe-decisions-gherkin.txt` §3 asks for a `Cancel` on the same
  card; three proposals now own the card.
- STE: B asserts exact prose.

#### DL-06 — NEW — `deadlines_and_extensions.feature` — finish and extend (5 scenarios)
Sources: `finishable-gherkin.txt` A, B, D, `msw-243-gherkin.md` §4.
Proposed: `A deadline that passes after an extension opens a new decision`, `Marking
a turn missed does not add a second fill-in`, `The empty state names the control
that closes the round`, `A classic event finishes after an extended deadline`, `The
host extends a deadline that passed days ago`.
- **Flag:** (ii) A and `msw-243` §4 both describe a late extension; A reopens a
  decision, `msw-243` closes the overdue card. They can both be true, but the text
  does not say which card the host sees.
- **Flag:** (iii) D repeats the steps of A end to end. Keep D as the acceptance
  test and A as the unit behaviour, or drop one.
- STE: none.

#### DL-07 — NEW — `deadlines_and_extensions.feature` — host adds a late file (2 scenarios)
Source: `host-submit-gherkin.txt`.
Proposed: `The host adds a late file and the round continues`, `The host cannot add
a file without a turn`, `The host add message states the deadline as a Discord
timestamp`.
- **Flag:** none of (i)–(iv).
- STE: `And the app marks the turn late and added by host` is terse but active.

#### DL-08 — CHANGED — `deadlines_and_extensions.feature` — reminders (5 scenarios)
Source: `msw-225-gherkin.md` §3, §5.
- Current (`:65`): `@pending Scenario: Reminders follow the percentage ladder` …
  `Then the bot sends one reminder at each step`
- Proposed: adds `And the bot sends the reminders in order / And the bot sends no
  reminder twice`; plus `A clock jump delivers each missed reminder once`, `A
  progress reminder names the action`, `The claim reminder names both answers`.
- **Flag:** none of (i)–(iv).
- **Flag:** the clock-jump scenario names `50 percent`, `80 percent`, `95 percent`
  in one `Then`, which is three observations. Split the assertion.
- STE: `Then the bot sends the 50 percent reminder, then the 80 percent reminder,
  then the 95 percent reminder` is three instructions in one sentence.

#### DL-09 — APPLIED — `deadlines_and_extensions.feature` — A classic claimed deadline miss counts as seen
Source: `hardening-gherkin.txt` §4.
- Evidence: `:102` already carries `And the bot tells the participant that the
  track goes on to the next person`, which is the proposed added step.
- **Flag:** none. Drop it.
- STE: none.

---

## `specs/features/fill_ins.feature`

#### FI-01 — CHANGED — `fill_ins.feature` — The host passes a stranded track unchanged
Sources: `msw-243-gherkin.md` §1, `msw-253-gherkin.md` §2.
- Current (`:182`): `Then the app stops any active fill-in chain / And the app
  closes the fill-in decision / And the track keeps no holder / And the audit log
  records the pass`
- Proposed A (`msw-243`): adds `And the app counts the turn as resolved / … / And
  the next round can open when every turn is resolved`.
- Proposed B (`msw-253`): `A stranded turn offers the pass on the next-step card`.
- **Flag:** (ii) B says the pass is not behind a dialog; `safe-decisions` §2 says
  the pass needs a `Pass track <code> unchanged?` confirm. Opposite.
- **Flag:** (iv) the current name is mapped once. A keeps it; B is new, so no
  break.
- STE: B's `And the pass action is not behind another dialog` is a UI assertion.

#### FI-02 — CHANGED — `fill_ins.feature` — The fill-in review explains a track that no one can take
Source: `msw-243-gherkin.md` §3.
- Current (`:205`): `Then the review says that no one can take the track / And the
  review offers an action that passes the track on unchanged / And the review says
  what happens to the track after the action`
- Proposed: adds `And the review offers no pass when the turn cannot be passed`.
- **Flag:** (ii) `safe-decisions` §1 wants `Cancel` focused and `Pass unchanged`
  not focused in the same empty dialog.
- STE: none.

#### FI-03 — CHANGED — `fill_ins.feature` — The host sets the fill-in due time
Source: `r3-words-gherkin.md` §4.
- Current (`:109`): `When the host appoints a fill-in without a due time / Then the
  due time is 24 hours from the appointment`
- Proposed: `Then the due time is the later of the round deadline and 24 hours from
  now` … `When the host sets a due time before the round deadline / Then the app
  refuses the appointment`.
- **Flag:** (i) D-069 says a fill-in offer has a separate claim window and the
  claim starts the edit due time; D-040's due-time default is superseded. The
  proposal also contradicts `docs/EVENT_SETTINGS.md` `fill_in_window` (24 hours)
  and `fill_in_claim_window` (6 hours). Cite D-069 and the two rows before the
  change.
- **Flag:** (ii) it contradicts the current scenario's own `When the host sets a
  due time before the round deadline / And the fill-in claims the offer / Then the
  due time stays as the host set it`.
- **Flag:** (iv) the current name is mapped once.
- STE: none.

#### FI-04 — NEW — `fill_ins.feature` — safe decisions (3 scenarios)
Source: `safe-decisions-gherkin.txt` §1–§3.
Proposed: `The empty fill-in dialog does not pass on Enter`, `A pass of a stranded
track needs a confirm`, `A decision card offers Cancel and states each consequence`.
- **Flag:** (ii) scenario 3's `Cancel` contradicts DL-05 (`Keep waiting` focus) and
  H-12 (`no Cancel or Keep waiting`).
- **Flag:** the file targets `specs/features/fill-in.feature`,
  `mission-control.feature`, and `async-queue.feature`. None exists; the real
  files are `fill_ins.feature`, `host_ui.feature`, and `async_queue.feature`. Fix
  the paths before approval.
- STE: `Then the dialog opens with focus on "Cancel"` and `"Pass unchanged" is not
  focused` are UI-state assertions with no domain result.

---

## `specs/features/async_queue.feature`

#### A-01 — APPLIED — `async_queue.feature` — three hardening scenarios
Source: `hardening-gherkin.txt` §1, §2, §7.
- Evidence: `The queue stops offers at the claim cap` (`:275`), `A pause during a
  release wave stops the offer` (`:283`), `A failed release wave sends nothing and
  runs again` (`:288`).
- Residual wording: `hardening` §1 says `And the wave report names the claim cap
  as the reason`; the file says `And the queue reports the claim cap as the
  reason`. §7 says `Then the app writes no offer and no wave mark`; the file says
  `Then the queue sends no offer for that wave`.
- **Flag:** none. Drop the set; keep the two wording preferences if the owner
  wants them.
- STE: none.

#### A-02 — DROP — `async_queue.feature` — delete a scenario that does not exist
Source: `ports-gherkin.txt` §18.
- The proposal says delete `@pending A late seed can get a minimum editor quota`
  and that it says "extra handoff quota". No such scenario exists in any feature
  file (`grep` returns 0). The existing text is `The late track gets a minimum
  editor quota` in `join_and_seed.feature:308`, and it uses "claim cap".
- **Flag:** (iii) the target is already gone or was never there. Nothing to do.
- STE: none.

#### A-03 — NEW — `async_queue.feature` — queue counts and wave times (3 scenarios)
Source: `safe-decisions-gherkin.txt` §4–§6.
Proposed: `The async queue adds exposed, offered, and waiting pairs`, `A late seed
explains the extra claim`, `The event facts name both wave times`.
- **Flag:** none of (i)–(iv). D-025 (two waves, two hours apart) supports the third.
- **Flag:** the file targets `async-queue.feature`; the real name is
  `async_queue.feature`.
- STE: `Then the card says "8 exposed · 2 offered of 90 possible."` asserts exact
  prose and uses a middle dot. Rewrite as counts and a rule.

---

## `specs/features/participation.feature`

#### P-01 — CHANGED — `participation.feature` — The status command offers to change the choices (3 rival texts)
Sources: `claim-cap-gherkin.txt` §2, `participant-components-gherkin.txt` §2,
`no-options-gherkin.txt` §2.
- Current (`:71`): `Then the DM has a "Change tracks" button and a "Change
  timezone" button`
- Proposed A (`claim-cap`): keeps the name, adds `When the participant presses
  "Change tracks" / Then the bot shows the same select menu as the join question`.
- Proposed B (`participant-components`): `Then the DM has a "Change limit" button
  and a "Change timezone" button`.
- Proposed C (`no-options`): adds `And after the signups close the DM has only the
  "Change timezone" button` — which the file already owns as its own scenario at
  `:76`.
- **Flag:** (ii) "Change tracks" versus "Change limit".
- **Flag:** (iii) C duplicates `The status command offers only the timezone after
  the signups close`.
- **Flag:** (iv) the current name is mapped once
  (`crates/swap-engine/tests/participant_commands.rs:1299`). B renames the button
  but keeps the scenario name, so the gate survives; A and C change steps only.
- STE: none.

#### P-02 — CHANGED — `participation.feature` — An old Change tracks button does nothing after the signups close
Sources: `claim-cap-gherkin.txt` §2, `participant-components-gherkin.txt` §2.
- Current (`:82`): `Scenario: An old Change tracks button does nothing after the
  signups close`
- Proposed A (`participant-components`): `Scenario: An old limit button does
  nothing after the signups close`.
- **Flag:** (iv) the current name is mapped once
  (`crates/swap-engine/tests/participant_commands.rs:1361`). The rename breaks it
  unless the test comment changes in the same commit.
- STE: none.

#### P-03 — APPLIED — `participation.feature` — The status command shows the turns and the due times
Source: `bot-gherkin.txt` §6.
- Evidence: `:61` already says `Then the bot shows the number of edited tracks /
  And the bot shows the open offer with the time by which the participant must
  claim it / … / And the bot shows the track as working with its due time`.
- Residual: `bot-gherkin` adds `And the bot shows each due time as a Discord
  timestamp` and `And the bot shows names only when the event uses the open
  schedule`. The second one is a D-045 rule worth having.
- **Flag:** none of (i)–(iv).
- STE: none.

#### P-04 — NEW — `participation.feature` — the track card and the help text
Source: `msw-235-gherkin.txt` §3.
Proposed: `A claim sends the persistent track card`, `The help text names no
command`.
- **Flag:** (ii) `The help text names no command` contradicts
  `ops.feature:63` `The help text names only the current commands` and `:66` `And
  the help text names the stepin command`.
- **Flag:** (i) the card's `Title button` cannot open the name form while a turn is
  open; the proposal's own open question says the engine forbids it. D-066 (final
  title fallback) decides who names a track.
- STE: "track card" is a UI noun.

#### P-05 — NEW — `participation.feature` — status and pause (4 scenarios)
Sources: `participant-components-gherkin.txt` §2, §6, §7.
Proposed: `The second status command edits the first status message`, `The pause
confirmation says an open offer survives`, plus the picker scenarios.
- **Flag:** none of (i)–(iv).
- STE: none. Short and active.

#### P-06 — APPLIED — `participation.feature` — the `@pending` tag on strict participation
Source: `plan-truth-gherkin.md`.
- Evidence: `participation.feature:7` `Scenario: Strict participation requires a
  high enough claim cap` carries no `@pending`.
- **Flag:** none. The tag change landed.
- STE: none.

#### P-07 — NEW — `participation.feature` — The host raises a claim cap during schedule review
Source: `plan-truth-gherkin.md`.
- **Flag:** none of (i)–(iv). `docs/EVENT_SETTINGS.md` already says the host can
  raise one cap after the roster lock.
- **Flag:** the proposal keeps `@pending`, which the gate allows.
- STE: none.

---

## `specs/features/scheduling.feature`

#### S-01 — CHANGED — `scheduling.feature` — The plan check refuses a lock with an invalid round (2 rival texts)
Sources: `lock-audit-gherkin.txt` §1, `formal-gherkin.txt` §scheduling.
- Current (`:69`): `And a round of the plan leaves a person out` … `And the app
  names the round` … `And the app tells the host to generate the schedule again`
- Proposed A (`lock-audit`): `And a round of the plan leaves a cell empty` … `And
  the app names the round and the empty cell` … `And the app tells the host to
  fill the cell or confirm that it stays empty`.
- Proposed B (`formal`): `And the app names the round and the reason`.
- **Flag:** (ii) A and B rewrite the same two steps.
- **Flag:** (iv) the current name is mapped once
  (`crates/swap-engine/tests/classic_flow.rs the_plan_check_refuses_a_lock_with_an
  _incomplete_round`). Both keep the name, so the gate survives.
- STE: none.

#### S-02 — NEW — `scheduling.feature` — empty cells and the lock (5 scenarios)
Sources: `lock-audit-gherkin.txt` §2, `plan-truth-gherkin.md`, `MSW-248-gherkin.md` §2.
Proposed: `The planner refuses the lock while a cell is empty`, `The host confirms
the empty cells before the lock`, `A committed schedule shows its empty cells`, `A
locked plan with empty cells shows the count`, `A locked plan shows its warnings
above the matrix`.
- **Flag:** (ii) the status-chip string `Locked · 2 empty cells` appears in two
  files with two scenario names.
- **Flag:** (iii) `docs/EVENT_SETTINGS.md` already records the empty-cell override
  (MSW-217) as a rule, so part of this is a settings row, not new behaviour.
- STE: "status chip" is a UI noun.

#### S-03 — NEW — `scheduling.feature` — settings edit family (7 scenarios)
Source: `setup-edit-gherkin.txt`.
Proposed: `Setup saves the current event`, `A schedule change clears the plan`, `A
locked event refuses a core setting`, `The round length changes after the lock`,
`A change cannot break stored data`, `The setup page edits the current event`, `A
revealed event no longer changes`.
- **Flag:** none of (i)–(iv). D-056 covers the round length after the lock.
- **Flag:** `The setup page edits the current event` asserts UI copy (`Then the
  page title is "Event setup"`) and belongs in the UI gate.
- STE: `When the host changes the name, the mode, the rounds, the windows, the
  pack type, the claim cap, or the quiet hours` is one 24-word `When` with seven
  actions. `STE.md` rule 6 splits it.

#### S-04 — NEW — `scheduling.feature` — the refused schedule offers its fix
Source: `plan-truth-gherkin.md`.
- **Flag:** (iii) it restates `An infeasible schedule is refused`
  (`scheduling.feature:35`) plus `participation.feature:7`. Add one action step
  there instead of a new scenario.
- STE: none.

---

## `specs/features/core_invariants.feature`

#### C-01 — NEW — `core_invariants.feature` — A second add of the same file is refused
Source: `host-submit-gherkin.txt`.
- **Flag:** (iii) the proposal quotes `Scenario: A second sender does not submit
  twice` as current text. No feature file holds it; the nearest rule is `A second
  seen record for one pair fails` (`core_invariants.feature:40`), which covers the
  seen pair, not the duplicate file.
- **Flag:** (iii) `delivery.feature:22` `A resubmission keeps every version` says
  the opposite for a participant resubmission. Say which actor the rule covers.
- STE: `Then the app refuses with "That file is already the current version."`
  asserts exact prose.

---

## `specs/features/anonymity.feature`

#### N-01 — NO-OP — `anonymity.feature` — the delivered audio file name
Source: `audio-gherkin.txt` §5.
- The proposal changes no text. It maps a new test to `The outbound file name hides
  the lineage` (`anonymity.feature:16`).
- **Flag:** none. This is a mapping change, not a Gherkin change. Do it in the
  audio-scrub PR with F-03.
- STE: none.

---

## A new feature file

#### X-01 — NEW — `specs/features/handover.feature` — the handover sheet (5 scenarios)
Source: `MSW-245-gherkin.md`.
Proposed: `The host saves the sheet before the schedule is locked`, `The host saves
the sheet during the event`, `A gap and a fill-in are explicit rows`, `The CSV
header is stable`, `The printable page has no script`.
- **Flag:** none of (i)–(iv). The behaviour shipped in MSW-245 with no scenario.
- STE: `And the table fits a 1024 pixel print width` is a pixel assertion;
  `printable page` and `CSV header` are format nouns. `And the first table line is
  exactly "round,track_code,..."` asserts a literal, which the STE review will
  reject even though a schema test needs it.

#### X-02 — NEW — `specs/features/setup.feature` — host setup (3 scenarios)
Source: `MSW-232-gherkin.md`.
Proposed: `The first run has one next step`, `A round count below the plan is
refused before the save`, `A stored seed deadline in the past is shown as passed`.
- **Flag:** (ii) `The first run has one next step` duplicates O-10 (`setup-
  readiness` B, `The first-run card follows the missing setup step`).
- **Flag:** the proposal's own open questions ask whether the first-run order is a
  domain rule. It is not recorded in any decision, so it cannot be approved as a
  rule yet.
- STE: `Then the note and the primary action name the server and channels` is a
  layout clause.

#### X-03 — NEW — `specs/features/ux_guidance.feature` — every state tells people what they can do (6 scenarios)
Source: `formal-gherkin.txt`.
Proposed: `The deadline prompt offers a way to finish the turn`, `A claim sends the
track with the next step`, `Mission control names the next round as the host
task`, `An extension message says to send the file`, `Mission control shows the
next host step after the last round`, `A fill-in decision always has an action`.
- **Flag:** (iii) four of the six already exist under other names:
  `deadlines_and_extensions.feature:53`, `host_ui.feature:100`, `:107`,
  `deadlines_and_extensions.feature:59`, `scheduling.feature:35`. Only `A claim
  sends the track with the next step` and `A fill-in decision always has an action`
  are new.
- **Flag:** (ii) `Mission control shows the next host step after the last round`
  duplicates `host_ui.feature:107` and `:113`.
- STE: none in the new two.

#### X-04 — NEW — `specs/features/late_seeds.feature` — one scenario
Source: `phase-copy-gherkin.md` §3.
Proposed: `The late-seed decision names the track and both outcomes`.
- **Flag:** (iii) `join_and_seed.feature:300` already owns the late-seed review,
  and `:320` owns the refusal copy. Add one step there; do not open a sixth
  feature file for one scenario.
- **Flag:** the target file does not exist, and `ai-rules/GHERKIN.md` says one
  feature per domain area, not one per slice.
- STE: none.

---

## Mechanical STE and Gherkin violations, summarized

Counted with `grep` over the 52 sources. Nothing was fixed.

| Rule | Evidence | Files |
|---|---|---|
| UI and implementation nouns (`pixel`, `zoom`, `toast`, `chip`, `pill`, `badge`, `tooltip`, `chevron`, `modal`, `sidebar`, `column`, `legend`, `rail`, `menu`, `table`, `tab`) | 100 hits. No current feature file uses any of them (`grep -c` returns 0 for all 16). | `msw-248`, `claim-cap`, `mission-truth`, `menu-click`, `plan-truth`, `restore-truth`, `MSW-234`, `r3-words`, `lock-audit`, `host`, `truth`, `participant-components`, `msw-254`, `carry-and-status`, `MSW-252`, `MSW-245`, `setup-readiness`, `reveal-and-overlap`, `msw-241`, `firstlaunch` |
| Exact prose asserted in a `Then` | `Then the app reports "Reveal ZIP saved as monsquaz-reveal.zip in Downloads."`, `Then the publish dialog says "4 tracks have no title"`, `Then the bot answers "That offer ended; nothing changed."`, `And the alert repeats the exact reason that the member read` | `msw-254`, `pack-and-cap`, `participant-components`, `claim-cap` |
| Two or more actions in one step | `When the host passes the track unchanged or a fill-in submits`; `Then the bot sends the 50 percent reminder, then the 80 percent reminder, then the 95 percent reminder`; `When the host changes the name, the mode, the rounds, the windows, the pack type, the claim cap, or the quiet hours` | `finishable`, `msw-225`, `setup-edit` |
| Passive voice with no actor | `And the open decision is closed`; `Then the file goes through the same intake as a participant upload`; `Then the count in Dismiss all expired offers equals the expired offers in the list` | `msw-225`, `host-submit`, `r3-words` |
| Undefined new terms | `nonce`, `incomplete backup`, `bot key`, `Close joining`, `re-join note`, `track card`, `status chip` | `gherkin-batch2`, `MSW-249`, `msw-238`, `MSW-252`, `phase-copy`, `msw-235`, `msw-248` |
| Banned synonym | `handoff budget` for claim cap (`ai-rules/DOMAIN.md` bans it) | `no-options` |
| Metaphor | `sells no join` | `mission-truth` |
| Missing actor | `The setup draft status is plain text`; `No host screen shows one sentence twice` | `setup-readiness`, `truth` |
| Duplicate scenario name inside one file (hard gate break) | `A refused seed names the reason and the fix`, seven times | `claim-cap` |
| Wrong or missing target path | `fill-in.feature`, `mission-control.feature`, `async-queue.feature`, `planner.feature`, `join_seed.feature`, `late_seeds.feature`, `setup.feature`, `handover.feature`, `ux_guidance.feature`, `host_copy.feature`, `pack_upload.feature` | 11 files |
| No `should`, no contraction, no `etc.`/`e.g.`/`and/or`, no sentence over 25 words | checked over all 52 files | clean |

## What the owner must decide

1. **J-01** the join claim-cap question: keep it (glossary and settings say so),
   or change `ai-rules/DOMAIN.md` and `docs/EVENT_SETTINGS.md` first.
2. **DL-02** the extension controls: hour buttons or one Extend with a confirm.
3. **H-10/R-10** stream-safe mode: hide the host tools or keep them.
4. **O-04** one channel for both posts: the file and the proposal disagree, and
   no decision records the owner note.
5. **F-01/F-02** the track format: D-087 is cited but is not in the log.
6. **R-05/R-12** the reveal DM: hide the seed owner or name the seed owner.
7. **FI-03** the fill-in due time: D-069 and the two settings rows.
8. **J-04** the refused-seed family: seven scenarios, one name; pick the names
   before the text can land.

Everything else is a merge, a delete, or a test-mapping change that the dossier
already names.
