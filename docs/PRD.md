# Monsquaz Swap — Product Requirements

Status: **v0.1 draft, pending adversarial review**
Owner: Patrik Weibull
Last updated: 2026-11-28
Language: requirements, constraints, risks, and open questions follow
ASD-STE100 Simplified Technical English (`ai-rules/STE.md`). Narrative sections
are explanatory. If a narrative sentence conflicts with a requirement, the
requirement wins.

This is the hand-written product contract. Architecture and agent rules live in
`ai-rules/`; every event knob is in `docs/EVENT_SETTINGS.md`; acceptance
scenarios live in `specs/features/`.

## 1. Problem & evidence

The original Monsquaz Swap proved the format: a group of people each seed a
track, pass it anonymously, and reveal a collaborative album. It ran on a
website, and the website became the bottleneck:

- accounts and logins were friction; some people never completed signup;
- uploads/downloads were clunky, versions were easy to lose, and filenames were
  confusing;
- people forgot deadlines; notifications were weak;
- skips, dropouts, and fill-ins were manual and error-prone;
- the host had to run, pay for, and maintain a server;
- assembling the reveal and credits was manual.

Discord already provides identity, roles, channels, DMs, and file transport.
The remaining job is a small local host app that runs the bot, keeps the
schedule and files, and makes the host's decisions one click.

## 2. Users & jobs-to-be-done

| User | Job | Context |
|---|---|---|
| **Host** (primary) | Run a complete anonymous swap without a server, with control over deadlines, skips, and the reveal. | Non-technical; Windows or Linux; will tolerate a 5-minute bot setup, not a terminal. |
| **Participant** | Join by submitting a seed, receive a track they have never touched, edit it, submit before the deadline, and see the album at the end. | Desktop or mobile Discord; may skip, pause, or leave; may not know the schedule. |
| **Fill-in** | Cover a skipped slot without ever receiving the same track twice. | May be a dedicated volunteer, someone who signed up but never seeded, or a seeded participant who takes one extra turn in a round. |
| **Co-host** | Help with nudges, extensions, pauses, and decisions; may see the mapping. Decided, building in MSW-117 (D-059). | Trusted helper; actions audited. |
| **Server member** | Watch the reveal and celebrate. | No assignments; no spectator role needed. |

Not a user: an anonymous website visitor; a public API consumer; a mobile app
user (Discord is the mobile client).

## 3. Goals, success metrics, kill criteria

**Goals**

1. A host can install the app, connect a bot, and run a complete event without a
   server or a terminal.
2. The hard invariants hold: nobody works on a track twice; nobody receives
   their own track.
3. Participants never learn authors/titles before reveal; the host can see the
   mapping.
4. The host can handle skips, late work, leaves, extensions, and fill-ins
   without breaking the schedule or silently advancing.
5. The reveal is a delightful show and a clean album package.
6. The app ships on Windows and Linux with GitHub Releases.

**Success metrics**

| Metric | Target |
|---|---|
| Host setup time (token → bot online) | ≤ 5 minutes |
| Invariant violations in simulation (10k seeds) | 0 |
| Event completion (active assignments resolved) | ≥ 95% |
| Queue exposure coverage for active participants | ≥ 95% of the planned pairs, with gaps reported |
| Participants reporting they would join again | ≥ 90% |
| Critical anonymity leak in the red-team review | 0 |
| Host interventions per round | ≤ 2 (excluding deliberate extensions) |
| Public release install success on clean VMs | Windows 10/11 + Ubuntu 22.04/24.04 |

**Kill / pivot criteria**

- Discord blocks the BYO-bot DM flow or makes the required scopes impractical.
- Tauri cannot produce reliable Windows + Linux installers for the target hosts.
- Anonymity cannot be maintained against ordinary participants even with the
  scrub/filename controls (then reframe as "anonymous-ish" or change the format).
- The host burden remains above ~10 minutes per round after automation.

## 4. Non-goals

- A website, hosted service, accounts, or passwords.
- In-app chat, public ratings, leaderboards, or competitive scoring.
- A spectator role; the reveal is whole-server.
- macOS support in v1 (deferred until Apple signing/notarization is funded).
- Auto-update in v1 (release wiring only).
- Windows code signing in v1 (SmartScreen warning documented).
- Perfect anonymity against the host, Discord, or server admins.
- Full album audio rendering in v1 (module preview only; rendering later).
- Built-in live streaming; the host uses OBS/Twitch/YouTube.
- Mobile native app.
- Import from the old website in v1 (a later nice-to-have).

## 5. Scope & walking skeleton

**First slice (walking skeleton):** setup wizard → create event → join/seed →
close Round 1 → generate a classic schedule → one offer/claim/submit round →
reveal one track with credits. This proves the Tauri ↔ bot ↔ SQLite ↔ file loop.

**v1 scope:** both classic and queue modes; classic groups/participant rotation;
one global queue for queue mode, with the diversity objective; claim-first delivery;
skips/fill-ins; deadlines/extensions; starter pack and file pipeline; anonymity and
reveal presenter; exports; Windows + Linux installers.

**Deferred:** album audio render, listening party, macOS, auto-update, paid
signing, old-site import, public archive page.

## 6. Requirements

Priorities: must / should / could / wont. Verification is a Gherkin feature or a
named command. IDs are stable.

### Host app & onboarding

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-HOST-001 | must | The app SHALL guide the host through bot token entry, validation, invite, channel mapping, and a DM test in six steps. | `specs/features/ops.feature` |
| REQ-HOST-002 | must | When the token is valid, the app SHALL show the bot identity and online status without ever revealing the token. | `ops.feature` |
| REQ-HOST-003 | must | The app SHALL store the token in the OS keychain; if unavailable, it SHALL refuse silent plaintext storage and offer an explicit fallback. | `security.feature` |
| REQ-HOST-004 | must | The app SHALL run the bot while the window is closed to tray, and SHALL stop it only on explicit Quit. | `ops.feature` |
| REQ-HOST-005 | should | The app SHALL provide a mission-control dashboard with the next action, bot health, at-risk participants, and pending decisions. | UI test |

### Event lifecycle

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-EVENT-001 | must | The host SHALL create an event with mode, length, deadlines, groups, and the event settings in `EVENT_SETTINGS.md`. A starter pack is optional: the event has a pack when the host adds one (D-117). | `ops.feature` |
| REQ-EVENT-002 | must | The event SHALL move through Draft → Signup/Seed → Schedule review → Active → Paused → Reveal → Archived. The host pause action that enters Paused: decided, building in MSW-113 (D-055). | `ops.feature` |
| REQ-EVENT-003 | must | When the schedule is committed, the app SHALL lock core rules and allow only operational knobs to change with an audit entry. | `scheduling.feature` |
| REQ-EVENT-004 | should | The host SHALL clone a past event's settings and archive/export/import event bundles. | `ops.feature` |
| REQ-EVENT-005 | must | The app SHALL bind one active event per Discord server and store past events in a library. | `ops.feature` |

### Join, seed, leave

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-JOIN-001 | must | A guild member SHALL join by submitting a valid seed file and accepting the rules; joining without a seed is allowed but does not make them a participant. | `join_and_seed.feature` |
| REQ-JOIN-002 | must | Joining SHALL include a DM handshake; if DMs are blocked, the bot SHALL offer a host-approved private-thread fallback. In the thread the participant SHALL send a file, or a link alone, in a message that mentions the bot; the bot SHALL read such a link like a DM link (D-123). The thread notice and each message that asks for a file SHALL say so, and no other message SHALL (D-121, D-122). The hint for a thread message with no visible file SHALL come at most once per day. | `join_and_seed.feature` |
| REQ-JOIN-003 | must | The signup SHALL record max handoffs, optional away dates, and notification preferences. The bot SHALL NOT ask a participant for a timezone (D-117); every time in a DM is a Discord timestamp. The join DM SHALL NOT ask for the claim cap; it SHALL state the cap and offer one Change limit button. | `join_and_seed.feature` |
| REQ-JOIN-004 | must | When the host locks the roster, a signup with no Round 1 track SHALL leave the swap and SHALL get one DM that says so (D-117). The host CAN add the person again as a fill-in. | `join_and_seed.feature` |
| REQ-JOIN-005 | must | A participant SHALL leave at any time after one confirmation. A claimed or overdue track SHALL become skipped_after_claim and count as seen. An unclaimed offer SHALL become skipped_before_claim and SHALL NOT count as seen. The track SHALL return unchanged. The seed SHALL stay in the event. Past credits SHALL keep the name. Future planned turns SHALL become gaps and SHALL NOT be removed. | `join_and_seed.feature` |
| REQ-JOIN-006 | must | Only the host SHALL start a return. The person SHALL confirm it. A confirmed return SHALL make the person active with their previous readiness and role, and SHALL give planned turns from the next round that opens. A skipped turn SHALL stay skipped. The invitation SHALL expire after 7 days. In schedule review, a confirmed return SHALL void the draft plan and the host SHALL generate the schedule again. | `join_and_seed.feature` |
| REQ-JOIN-007 | must | A Round 1 track after the Round 1 deadline SHALL be held for host approval while Round 1 is open, in both modes (D-117). A track after the host closes Round 1 SHALL be refused until the host reopens Round 1. A running queue SHALL take no new seeds. | `join_and_seed.feature` |
| REQ-JOIN-009 | must | The host SHALL be able to add a person on their behalf in any phase except Reveal and Archived. Before joining closes the person SHALL be signed up; a seed file SHALL make the person seeded at once. After joining closes the person SHALL become a fill-in. The host SHALL be able to claim, submit, skip, ask for an extension, and set a title for a person who cannot use Discord. Every host submission SHALL write one audit entry with the host as actor and the person as subject, and SHALL send one receipt to the person. A blocked person and a person in another open event SHALL be refused. | `join_and_seed.feature`, `deadlines_and_extensions.feature` |
| REQ-JOIN-010 | must | A guild member SHALL be able to sign up before Round 1 opens and SHALL get one DM when Round 1 opens. Members SHALL also be able to join while Round 1 is open. A seed file before Round 1 opens SHALL NOT be stored; the bot SHALL say that it tells the member when Round 1 starts. | `join_and_seed.feature` |
| REQ-JOIN-008 | must | The host SHALL be able to remove a participant (kick), to ban a participant, and to block a person in advance (D-110). A block SHALL cover every event of the host or one event. A block SHALL default to the event in hand; the host CAN choose every event (D-125). A block SHALL cover every account linked to the person. A ban SHALL remove the person, revoke the turn they hold, and keep their seed and edits; the host SHALL choose whether the public credits name the person. A blocked person SHALL NOT join, store a seed, receive an offer or a fill-in offer, be added by the host, or be restored until the host unblocks them. A blocked person SHALL get one neutral reply to a command and no answer to a DM or a file. | `join_and_seed.feature` |

### Scheduling (classic)

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-SCHED-001 | must | The scheduler SHALL never assign a participant their own track and never assign the same track to the same participant twice. | `scheduling.feature` |
| REQ-SCHED-002 | must | A full classic event SHALL run N total rounds for N seeded participants: Round 1 and N-1 exchange rounds. The round count SHALL follow the number of people; the host CAN cap it. Round 1 is a normal round (D-116). | `scheduling.feature` |
| REQ-SCHED-010 | must | The host SHALL open Round 1, with or without a starter pack, and SHALL set the Round 1 deadline. The host SHALL close Round 1 softly and lock the roster in one action. At least two Round 1 tracks are required. | `join_and_seed.feature` |
| REQ-SCHED-011 | must | One classic round SHALL have one shared deadline. A planned offer SHALL expire at that deadline, and a claim SHALL use the same deadline. The default is 24 hours for every exchange round. The final exchange round uses the round length unless the host sets a final round length. A fill-in offer SHALL use its own claim and edit deadlines (REQ-FILL-003). | `deadlines_and_extensions.feature` |
| REQ-SCHED-012 | must | The host SHALL choose strict full exposure or flexible participation. Strict SHALL refuse a plan when an active claim cap is below the exchange count. Flexible SHALL give the earliest exchange rounds up to the cap and report coverage gaps. | `participation.feature` |
| REQ-SCHED-013 | must | The host CAN record an away range for a participant in rounds mode. The planner SHALL skip overlapping projected rounds and report the gaps. The bot SHALL tell the person the rule, and at the start it SHALL name each round in which the person has no turn (D-117). Queue mode SHALL NOT take away dates; the host pauses the person instead. History SHALL stay in UTC. | `participation.feature` |
| REQ-SCHED-003 | must | Each round SHALL assign at most one track per participant and at most one participant per track. | `scheduling.feature` |
| REQ-SCHED-004 | must | The host SHALL preview, regenerate with a diff, manually edit, validate, lock, and commit the schedule; hard invariants SHALL block invalid edits. | `scheduling.feature` |
| REQ-SCHED-005 | removed | Removed by D-117: no schedule commitment, no `verify.txt`, and no `/swap verify`. | none |
| REQ-SCHED-006 | should | The planner SHALL show feasibility, group balance, and swap-cadence warnings, and explain infeasibility with the conflicted people/tracks. | `groups.feature` |

### Scheduling (queue)

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-ASYNC-001 | must | Queue mode SHALL use one global queue with a social-diversity objective. It SHALL NOT use participant groups, group migration, barriers, or reserved queues. | `queue.feature` |
| REQ-ASYNC-002 | must | Offers SHALL be claim-first. The claim window SHALL be 24 hours by default. The claim reminder SHALL be a setting (6h, 12h, none, custom) with a 12-hour default (D-041). One reminder SHALL go to the holder for each offer. A claim SHALL cancel it. The edit deadline SHALL start at claim. One daily release window SHALL run two dispatch waves at a wall-clock time in the stored host IANA zone (D-042). The release SHALL keep its local time across DST. | `queue.feature` |
| REQ-ASYNC-003 | must | The dispatcher SHALL support a deficit-ordered hybrid (default), strict precomputed queues, and an opportunistic pool. Each strategy SHALL preserve the seen ledger. | `queue.feature` |
| REQ-ASYNC-004 | must | Completeness SHALL mean exposure: every participant claims every track that the event plans to expose to them. Full N-1 exposure is the special case. Capped events report coverage and gaps. The app SHALL NOT promise edit completeness. The default length SHALL be N-1 for 12 or fewer participants and 6–8 rounds above 12. The host can choose full exposure after the planner shows the projected duration. | `queue.feature` |
| REQ-ASYNC-005 | should | The host SHALL be able to change the release time. Unclaimed offers SHALL shift. Claimed assignments SHALL keep their stated due date. | `queue.feature` |
| REQ-ASYNC-006 | must | The app SHALL protect against repeated unclaimed offers. It SHALL offer only to a Ready participant and SHALL report exposure gaps without looping. An expiry SHALL NOT start a cooldown or pause the person (D-117). The app SHALL offer an expired pair again only as a last resort, when no other eligible person can take the track (D-118). The app SHALL keep the expiry count of each person; the count only orders the fill-in list. | `queue.feature` |
| REQ-ASYNC-007 | must | The app SHALL show each participant a personal season view: tracks seen, tracks edited, days remaining, and the current offer. It SHALL NOT show group labels or a global queue. | `queue.feature` |
| REQ-ASYNC-008 | must | At the deadline the bot SHALL notify the host and show a decision card with a 6-hour response target. It SHALL NOT auto-advance. The one exception is the host opt-in auto-skip: after the grace, the track SHALL go back to the queue and count as seen (D-120). | `queue.feature` |
| REQ-ASYNC-009 | could | Queue mode MAY add optional genre or mood content tags to the diversity score after v1. It SHALL NOT add participant groups. | deferred |

### Groups

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-GROUP-001 | should | The planner SHALL suggest group count/sizes from the simulation lookup, with soft 5–12 bounds. | `groups.feature` |
| REQ-GROUP-002 | should | Group swaps SHALL rotate participants by default; track pools and merge/re-split are rotations the host can choose (D-089); with the default rotation, plan generation SHALL NOT merge groups; the app SHALL refuse rotate both (D-012); group membership is hidden from participants. | `groups.feature` |
| REQ-GROUP-003 | should | Groups SHALL swap every K rounds, with K≈T/4 (3–5 phases), and SHALL swap early when a group cannot fill (D-118). | `groups.feature` |
| REQ-GROUP-004 | should | An infeasible phase SHALL fall back to a global pool for that phase, preserve the seen ledger, and notify the host; the next phase restores groups. | `groups.feature` |

### Delivery, claim, submission

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-DELIVERY-001 | must | The bot SHALL offer a track with its opaque code and deadline; the file SHALL be sent only after the participant claims. | `delivery.feature` |
| REQ-DELIVERY-002 | must | An unclaimed offer SHALL expire after the claim window (default 24h) without marking the pair seen. The track SHALL go back to the queue. The person SHALL stay ready, SHALL get one DM, and SHALL move down the fill-in list. The host SHALL be told. No cooldown, strike, or automatic pause SHALL apply (D-117, D-118). | `queue.feature` |
| REQ-DELIVERY-003 | must | A claimed submission SHALL be downloaded immediately, hashed, validated, and stored; a receipt SHALL confirm what happens next. | `files.feature` |
| REQ-DELIVERY-004 | must | A participant SHALL resubmit before the deadline; the latest valid version wins and all versions are retained. A file that arrives after the deadline and before the round moves on SHALL count; its receipt SHALL say so, and the host SHALL see the turn marked late (D-123). | `delivery.feature` |
| REQ-DELIVERY-005 | must | If a DM is blocked, the bot SHALL use a host-approved private thread and alert the host; it SHALL never silently drop a delivery. | `delivery.feature` |
| REQ-DELIVERY-006 | must | If a claimed track cannot be submitted, the participant SHALL be able to skip after claim; the pair is seen forever and the track returns unchanged. | `delivery.feature` |

### Deadlines, reminders, extensions

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-DEADLINE-001 | must | Deadlines SHALL be soft by default: reminders and a host alert, never a silent automatic transfer. The one exception is the host opt-in auto-skip: when the host sets a grace, the bot SHALL skip a missed claimed turn that many hours after its deadline, count it as seen, tell the host, and send the person one DM (D-117). Auto-skip that the host turns on after Round 1 closes SHALL act only on deadlines that pass after the change. An approved extension SHALL reset the reminders, so the new deadline gets its own warning and skip time. | `deadlines_and_extensions.feature` |
| REQ-DEADLINE-002 | must | Reminders SHALL fire at 50%, 80%, and 95% of the window plus at the deadline. In rounds mode an unclaimed offer SHALL get the same 50%, 80%, and 95% reminders, with Claim and Skip. The bot SHALL NOT ask for a timezone or keep quiet hours (D-117). | `deadlines_and_extensions.feature` |
| REQ-DEADLINE-003 | must | A participant SHALL request +1h/+6h/+12h, at most 2 times for one turn. The extension policy SHALL be one event setting: "Always ask the host" (default) or "Approve the first 6 hours at once" (D-117). The host can override. | `deadlines_and_extensions.feature` |
| REQ-DEADLINE-004 | must | The host SHALL be able to extend one person, extend the round, pause the event, skip, fill, or advance, each with an audit entry. A pause SHALL freeze automatic offers, releases, reminders, and manual fill-in appointment (D-125). Event pause: decided, building in MSW-113 (D-055). | `deadlines_and_extensions.feature` |
| REQ-DEADLINE-005 | should | A bot outage SHALL be visible, and deadlines SHALL be extendable by the outage duration; DM messages sent while offline SHALL be reconciled on reconnect. | `ops.feature` |

### Skips & fill-ins

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-FILL-001 | must | A skip SHALL return the track unchanged and never count as an edit; a claim-then-skip SHALL count as seen. | `fill_ins.feature` |
| REQ-FILL-002 | must | A fill-in SHALL be a dedicated person that the host adds or an eligible seeded participant. A seeded participant SHALL take at most one extra turn in a round. A seeded participant SHALL be eligible only after they submit their own turn and only when the plan never gives them the stranded track. A fill-in SHALL never receive a track twice. Inside a tier, a person who pressed Step in ranks first, then fewer expired offers rank first. | `fill_ins.feature` |
| REQ-FILL-003 | must | Fill-in offers SHALL be sequential first-accept. The flow SHALL be host appointment, automatic chain, or an ordered host list. The auto-chain SHALL offer tier 2 while the 3-offer budget remains. A host decision SHALL open after the 3-offer budget or both tiers are exhausted, whichever comes first. Each chain or list offer SHALL have a claim window (default 6h) and an edit due time that starts at the claim (default 24h). A host appointment SHALL keep the due time that the host sets. The host list SHALL have no size limit. | `fill_ins.feature` |
| REQ-FILL-004 | must | A dedicated fill-in edit SHALL count toward the claim cap. A seeded participant's extra turn SHALL NOT count toward the claim cap. | `fill_ins.feature` |
| REQ-FILL-005 | must | If no eligible fill-in exists, classic SHALL pass the track unchanged; queue SHALL return it to the pool. | `fill_ins.feature` |
| REQ-FILL-006 | should | Credits SHALL mark a rescued turn with a fill-in badge, whoever did it (D-065). A fill-in SHALL be able to name the track if they are the final editor.  | `fill_ins.feature` |

### Files, pack, scrub

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-FILES-001 | must | The pipeline SHALL enforce the event's track format: the uploaded starter pack fixes it (D-087); with no pack it uses the default module set. It SHALL block executables and scripts. | `files.feature` |
| REQ-FILES-002 | must | The starter pack SHALL be optional: an event has a pack or no pack (D-117). A module file or a zip with one module format sets the track format. The app SHALL compare the samples of each Round 1 track with the pack and SHALL show the host a review card (Keep it or Ask for a new file). The app SHALL NOT refuse a file by itself (D-120). | `files.feature` |
| REQ-FILES-003 | removed | Merged into REQ-FILES-002 (D-118, D-120): the pack check is a host review card only. | none |
| REQ-FILES-004 | must | Format changes SHALL be forbidden by default. | `files.feature` |
| REQ-FILES-005 | must | Files over the event file limit SHALL be rejected with alternatives. A participant SHALL be able to send a direct https file link instead of an attachment (D-120). The bot SHALL refuse a link that is not https, a Discord file link, a private, loopback, or link-local address (also after a redirect), more than 3 redirects, a file over the event limit, and a web page. The bot SHALL run the normal intake on the bytes, SHALL NOT store or forward the link, and SHALL record only the link host in the audit log. The bot SHALL read a link only when the DM text is the link alone, and SHALL download it only for a participant with a turn that takes a file or while Round 1 is open (D-121). Any other link SHALL get the answer that an attached file gets, with no download (D-122). | `files.feature` |
| REQ-FILES-006 | must | Corrupt files SHALL be rejected with a clear reason and resubmission allowed; the app SHALL never crash on a bad file. | `files.feature` |
| REQ-FILES-007 | must | Module metadata SHALL be scrubbed where safe and A/B-render validated; untouched originals SHALL remain in a host-only vault. The scrub SHALL remove the song title, the song message, and the internal file names. It SHALL keep the sample names and the instrument names, except a name that holds the sender's own name (D-108). | `files.feature` |
| REQ-FILES-008 | should | A short module preview SHALL be available in the app; album audio rendering is deferred. | UI test |
| REQ-FILES-009 | must | The host SHALL be able to add a file for a participant who cannot send it (D-060). The file SHALL use the same intake as a participant upload. The turn SHALL count as submitted at the real time. A file after the deadline SHALL mark the turn late and added by host, keep the original deadline, and close the overdue decision. The participant SHALL get one short DM and the app SHALL write one audit entry with the real time. | `files.feature` |

### Anonymity

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-ANON-001 | must | Participant-facing surfaces SHALL NOT expose seed owners, contributors, original titles, comments, or the full schedule before reveal. | `anonymity.feature` |
| REQ-ANON-002 | must | Track codes SHALL be opaque and not derived from owner or submission order. No participant-facing text, file name, button label, or custom id SHALL show a track code (D-113); a message SHALL name a track by the reader's turn ("your Round 3 track", "your turn 2"). A delivered file SHALL be named `<Event>-R<round>-<Recipient>.<ext>` in classic and `<Event>-T<turn>-<Recipient>.<ext>` in the queue, and SHALL omit every other person and the version. Host texts SHALL name a track by its seed owner. | `anonymity.feature` |
| REQ-ANON-003 | must | Public progress SHALL be status + countdown only before the deadline; no per-person counts. | `anonymity.feature` |
| REQ-ANON-004 | must | By default, participants SHALL see only their own assignments. The host CAN choose an open schedule that shows who edits each track in each round, one line per track and no track code. The open schedule is the one setting without participant anonymity (D-114): no participant text SHALL promise secrecy in that mode. An open schedule SHALL NOT show owners, titles, or comments before the reveal (D-045). The join DM SHALL disclose the open schedule. | `anonymity.feature` |
| REQ-ANON-005 | must | Comments/questionnaire SHALL be host+reveal only by default; at reveal they are attributed with host redaction. | `anonymity.feature` |
| REQ-ANON-006 | must | Skips SHALL be host-only during the event and SHALL show as an anonymous count at the reveal (D-118). | `anonymity.feature` |
| REQ-ANON-007 | must | Stream-safe mode SHALL hide the mapping and redact IDs for screen sharing. | `anonymity.feature` |
| REQ-ANON-008 | should | The host-can-see disclosure SHALL appear in the rules; host participation is allowed with disclosure. | `anonymity.feature` |
| REQ-ANON-009 | must | The app SHALL NOT enforce a minimum participant count or show a small-event anonymity warning. The event rules SHALL state the anonymity limits and the host decides. | `anonymity.feature` |

### Reveal & export

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-REVEAL-001 | must | The host SHALL trigger the Discord reveal after the release stream; it SHALL publish atomically to the whole server. In queue mode Publish SHALL wait until every track is finished or the host stops the queue (D-124). A missing title SHALL stay advisory (D-125). | `reveal.feature` |
| REQ-REVEAL-002 | must | The reveal SHALL include final files, final titles, full per-round credits (fill-ins marked), comments, participant notes, and the schedule. A participant CAN add one optional note of at most 300 characters to each submitted turn, change or clear it until the reveal, and the reveal SHALL show it next to that edit with the author's name (D-117). | `reveal.feature` |
| REQ-REVEAL-003 | must | The presenter window SHALL show the lineage timeline, R1/final playback, and credits, with stream-safe mode. | `reveal.feature` |
| REQ-REVEAL-004 | must | The app SHALL export a full ZIP (finals, credits, manifest, cover, README) and a Markdown+HTML runbook. | `reveal.feature` |
| REQ-REVEAL-005 | should | Each participant SHALL receive a personal keepsake of every version they touched, with credits unlocked at reveal. | `reveal.feature` |
| REQ-REVEAL-006 | must | The album order SHALL be secret-shuffled by HMAC(track code, event secret), not submission order. | `reveal.feature` |
| REQ-REVEAL-007 | should | Large album and keepsake exports SHALL use the host-chosen delivery method. The default is a host-mediated neutral link. | `reveal.feature` |

### Ops, recovery, privacy, release

| ID | Pri | Requirement | Verification |
|---|---|---|---|
| REQ-OPS-001 | must | State SHALL persist in SQLite (WAL); the app SHALL recover from a crash without duplicate transitions. Automatic backups and a restore wizard: decided, building in MSW-115 (D-057). Delivery SHALL be at least once. A crash after Discord accepts a send can repeat that send until transport reconciliation lands. | `ops.feature` |
| REQ-OPS-002 | must | The app SHALL be single-instance and SHALL keep the bot running in the tray until explicit Quit. | `ops.feature` |
| REQ-OPS-003 | must | Every host override, mapping access, and security-relevant event SHALL be recorded in an append-only audit log. | `ops.feature` |
| REQ-OPS-004 | must | The app SHALL expose a participant view preview and a host dry-run simulator. | `ops.feature` |
| REQ-PRIV-001 | must | The app SHALL collect only necessary data, offer export/delete, keep no telemetry by default, and redact diagnostics. | `privacy.feature` |
| REQ-PRIV-002 | should | Album content SHALL default to CC BY-NC-SA 4.0 with participant authorship; the host is the data controller for their event. | `privacy.feature` |
| REQ-SEC-001 | must | The bot token SHALL never appear in the UI, logs, SQLite, or git; files SHALL never travel through IPC. | `security.feature` |
| REQ-SEC-002 | must | File handling SHALL resist path traversal, executable masquerading, archive bombs, and parser crashes. | `security.feature` |
| REQ-REL-001 | must | GitHub Actions SHALL build Windows NSIS and Linux .deb/AppImage on tags and publish a draft GitHub Release; no macOS in v1. | CI check |
| REQ-REL-002 | must | Auto-update SHALL be off in v1; Windows builds SHALL be unsigned with a SmartScreen note. | release docs |
| REQ-UX-001 | must | The UI and bot copy SHALL be English, i18n-ready, WCAG AA, keyboard-navigable, and free of color-only status. | UI test |
| REQ-UX-002 | removed | Removed by D-117: no participant timezone and no quiet hours. | none |

## 7. Constraints

- Discord: 20 MiB default upload; bot DM redistribution cap; 15-minute
  interaction token; 3-second initial response; no privileged intents needed;
  DM requires a mutual guild; CDN URLs expire.
- Tauri 2.12 / Rust 1.90+; WebKitGTK 4.1 on Linux; Windows 10+; macOS deferred.
- SQLite single writer; local files; no inbound server.
- BYO bot token; no shared bot service; no self-bot.
- MIT code; CC BY-NC-SA 4.0 album default.
- Solo developer; GitHub Actions; unsigned Windows.

## 8. Risks

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| DM delivery fails (closed DMs, no mutual guild) | high | high | mandatory handshake, private-thread fallback, host alert, preflight |
| Anonymity leak via filename/metadata/timing | high | high | opaque outbound names, scrub+A/B, batched release, public aggregate rules |
| Host becomes the bottleneck | high | high | mission control, one-click decisions, co-host, pause; dry run after v0.3.0 |
| Scheduler dead-ends after churn | medium | high | matching + Hall certificate, fill-ins, global fallback, never relax invariants |
| Linux WebKitGTK/packaging issues | medium | medium | test Ubuntu 22.04/24.04, `.deb` primary, simple UI |
| Discord API/limit change | medium | medium | pin Twilight, adapter boundary, capability probe, fix-it messages |
| File parser crash/malice | medium | high | sandboxed parser, allowlist, size cap, no auto-open |
| Data loss/corrupt DB | low | high | WAL, backups, restore drill, integrity check |
| Scope creep (render, streaming, macOS) | high | medium | milestones, non-goals, defer list |
| Unsigned Windows SmartScreen | certain | medium | document, offer checksum, pursue free signing later |

## 9. Milestones

See `docs/ROADMAP.md`. v1 is complete when classic + queue + groups + fill-ins +
reveal + exports work end-to-end on Windows and Linux, with the invariant and
anonymity test suites green.

## 10. Open questions & assumptions

| # | Question | Status / default | Trigger |
|---|---|---|---|
| 1 | Starter pack delivery: DM vs channel | DM to each participant at join/start; the host can also pin it. | Before REQ-FILES-002 |
| 2 | Default retention period after archive | Keep until host deletes; document; backups follow the count-based retention. | Before public release |
| 3 | Windows SmartScreen copy and checksum UX | Document; no signing in v1. | Before beta |
| 4 | Render pipeline (openmpt123 vs WASM) | openmpt123 sidecar; preview v1, render later. | Before REQ-FILES-008 |
| 5 | Release stream integration depth | Discord scheduled event + countdown; OBS external. | Before REQ-REVEAL-003 |
| 6 | Participant name changes between join and reveal | Join-time display name snapshot; refresh with host review. | Before REQ-REVEAL-002 |
| 7 | Queue content tags | Optional later; no participant groups. | After v1 |
| 8 | Expiry strike defaults | Closed by D-117: no strikes, cooldowns, or automatic pauses. An expiry only lowers the fill-in rank. | Closed |

**Assumptions**

- The host's machine is trusted and has a working internet connection during
  active periods; DM catch-up handles short outages.
- Participants are in the host's Discord guild and can receive DMs (or accept
  the fallback).
- Module files are typically <20 MiB; larger files are rare and host-mediated.
- The community accepts a local desktop app and a BYO bot token.
- The group lookup comes from an old simulation (`GROUPS_SIMULATION.md`); the
  app shows no fun score (D-117). Calibrate the lookup after the first two
  events.

## 11. Success definition for v1

- A host on a clean Windows 11 or Ubuntu 22.04 machine can install, connect a
  bot, create an event, run a classic event end-to-end, and publish the reveal
  without editing a file or database.
- The same flow works for a queue event with at least one skip and one fill-in.
- `scripts/check.sh`, the Gherkin suite, the property tests, and the release
  build are green.
- One real 8–12 person game day completes with no hard-fail in the red-team
  rubric.
