# Playtest runbook: first classic beta

Run this runbook after the first public release. The event is a real classic
event with 8 to 12 people. The goal is to test the product with real people,
not to prove the code.

The runbook has four main parts, then the survey and the findings template:

1. Before the event.
2. During the event.
3. The instrumented checklist.
4. After the event.

The tracker issue is MSW-195. The notes file is the evidence for that issue.

## How to use this runbook

- Read the whole runbook before you install the app.
- Use the exact labels in this document. The labels come from the build at the
  time of writing. If the app shows a different label, use the app and write
  the difference in the notes.
- Do not invent a control. If a step says that the build has no control, use
  the workaround in the step and write a finding.
- Keep one notes file and one screenshots folder for the whole event. The
  script `scripts/playtest-report.mjs` reads the notes file.
- Record times in UTC. The app shows local times. Discord timestamps show the
  reader's local time.

### Current build: differences from `docs/RUNBOOK.md`

These differences matter for this playtest. Check them before you start.

| `docs/RUNBOOK.md` says | The current build does |
|---|---|
| Open Settings and choose "Backups and restore" | "Backups and restore" is a card at the bottom of the Settings view. There is no separate page. |
| Open the presenter window | The Reveal view is the presenter. It is the "Reveal show" screen. |
| Export the runbook | There is no runbook export. The Album order in the Reveal view is the running order. |
| Personal keepsakes | Not built. The reveal ZIP has the final tracks, `credits.json`, `README.txt`, and `verify.txt`. |
| Map four channels | The app maps an announcement channel, a reveal channel, and an optional host channel. |
| Host alerts go to the host channel | Host alerts use the host channel when you map one, and the announcement channel when you do not. Fallback threads always go to the announcement channel. |
| Choose anonymity and reveal settings in setup | The classic wizard has no anonymity or reveal section. Anonymity is fixed by the event rules. Only "Schedule visibility" is selectable. |
| Expiry protection and re-offer settings | The classic wizard does not show them. A classic offer expiry only records the pair. There is no cooldown, pause, or decision card in classic. |
| Claim window for classic | The classic wizard does not show it. A classic round offer stays open until the round deadline, not a separate claim window. |
| Co-hosts | Not built. One host runs the app. |
| Event pause, event delete, event archive | Not built. The event stays at the reveal. |
| Re-send a lost DM | Not built. The participant runs `/swap status` again. |
| Participant password or account | Not built. Discord owns the account. The app has no accounts and no passwords. |

## Roles and kit

| Role | Who | Job |
|---|---|---|
| Host | The owner | Runs the app, decides, writes the notes. |
| Second pair of eyes | One trusted person | Watches Discord and the stream. Does not touch the app. |
| Instrumented participants | 2 or 3 volunteers | Take the staged roles in part 3. Brief them in private. |
| Other participants | 5 to 9 people | Join normally. Do not tell them the staged roles. |

Kit:

- one computer that stays awake and plugged in for the event;
- the installer, `SHA256SUMS`, and this runbook;
- a notes file (`node scripts/playtest-report.mjs --template > ~/monsquaz-playtest/notes.md`);
- a screenshots folder, named by scenario and UTC time
  (`~/monsquaz-playtest/screens/`);
- the participant survey (part 5), ready to post;
- the Discord server, with the bot invited and the channels made.

Tell every participant, before they join:

- the event is a beta, and you will take notes and screenshots of the host app;
- the screenshots stay private and are redacted before the public tracker;
- do not send screenshots of your DMs to the public tracker;
- the survey is anonymous;
- join with `/swap join`, then send one seed in the DM;
- enable direct messages from server members;
- do not delete the bot DM. If you lose it, run `/swap status`;
- a claim, a submission, and a claim-then-skip all count as "seen";
- you never get the same track twice;
- the reveal date and the album license.

## Part 1: before the event

Start 14 days before the first seed. Round 1 takes 7 days.

### 1.1 Choose the shape

1. Use classic mode. Do not use queue mode for this beta.
2. Use 8 to 12 people. Fewer than 8 does not test the group and fill-in paths.
   More than 12 adds a second group and a longer plan.
3. Keep the automatic length, or read the duration in the Schedule view before
   you lock. The default is Round 1 and one more round for each other
   track.
4. Set the round window to 48 hours for the first beta. A 48-hour round gives
   the group one day of slack. It does not change the expired-offer test: a
   classic offer expires at the round deadline.
   - The trade-off: 48-hour rounds make a 12-person event about one month long.
     If the group cannot give a month, use 24-hour rounds. The expired-offer
     test then runs at the round boundary. Write the choice in the notes.
5. Keep "Schedule visibility" at "Own assignments only (recommended)". The
   open schedule is a separate product test, not this one.
6. Keep full coverage (strict). Every person must choose a claim cap that is at
   least the exchange round count. The join card asks for "how many tracks you
   will edit". Tell people to press the first number. That number is the
   minimum and it satisfies strict coverage.
7. Keep the group suggestion at the default. For 8 or 9 people the app uses one
   group. For 10 to 12 people it can use two groups. Read the Schedule view
   before you lock.

Do not promise a date that the app's "Reveal estimate" does not show. The
estimate is in "Event facts" on Mission control.

### 1.2 Install

1. Download the release from GitHub Releases:
   - Windows: the NSIS installer (`.exe`);
   - Linux: the `.deb` or the `.AppImage`.
2. Verify the download:
   - Linux: `sha256sum -c SHA256SUMS`;
   - Windows: compare `Get-FileHash ".\Monsquaz Swap_<version>_x64-setup.exe" -Algorithm SHA256`
     with the value in `SHA256SUMS`.
3. Windows is unsigned. SmartScreen shows "Unknown publisher". Continue only
   for the release you verified. Smart App Control can block the app. Do not
   turn off a security feature for the event. Use the Linux build or another
   computer.
4. There is no auto-update. Do not look for an update prompt. Keep the
   installer and the checksum for the notes.
5. Open the app. On a new install, the first screen is "Set up Monsquaz Swap".
6. Keep the app open for the whole event. Closing the window usually hides the
   app to the tray, and the bot keeps running. If the app has no tray, closing
   the window stops it. To stop the app, use the tray menu and choose "Quit".

### 1.3 Make the Discord server and channels

1. Use one server for the event. The bot joins one server.
2. Make these channels:
   - an announcement channel, for example `#swap-announcements`;
   - a reveal channel, for example `#swap-reveal`;
   - a private host channel, for example `#swap-host`, that only the host and
     the second pair of eyes can see.
3. A separate reveal channel is best. The app warns when the reveal would use
   the announcement channel or the host channel, and it allows the choice.
4. Give the bot access to the announcement channel and the reveal channel. Give
   it the host channel too if you map one.
5. Do not give participants the host channel. Server moderators can read
   private threads.
6. Invite the bot with the permissions in the invite link. The link asks for
   Manage Messages, which the bot needs to pin the status post.
   The bot does not need a privileged intent and does not need a role.
7. Pin the join post in the announcement channel when Round 1 opens.

Current build: the private-thread fallback creates a thread in the announcement
channel. The participant is added to the thread. Test that the participant can
see it. If the participant cannot see it, the fallback fails. Send the file in
a participant DM by hand, and write a finding. Do not make the host channel
public.

### 1.4 Connect the bot

Use the current setup service. The token stays in the OS keychain.

1. In the app, open Settings. Choose "Add bot token". On a new install, choose
   "Connect the bot" on the first screen.
2. In the dialog "Connect the Discord bot", choose "Open the Discord Developer
   Portal".
3. In the portal, select "New Application" and give it a name.
4. Open the "Bot" tab. Select "Reset Token", then "Copy".
5. In the app, paste the token into "Bot key (a long password you copy)". Choose "Validate token".
6. Check "Bot identity". It shows the bot name and id.
7. Choose "Invite the bot to a server". Select the server. Authorize the bot.
8. In the app, choose "Check for new servers" if the server is not listed.
9. Select "Server", "Announcement channel", "Reveal channel", and "Host
   channel". The host channel is optional.
10. Choose "Save connection".
11. In "Send a test direct message", paste your Discord user id. To find it,
    open Discord User Settings. Select "Advanced", turn on "Developer Mode",
    right-click your name, and choose "Copy User ID".
12. Choose "Send test". The bot sends one direct message. The app does not send
    a file in the test.

If the keychain is not available, the app offers "Use this session only". The
bot stops when you quit the app. Write the token again after a restart.

If the token is exposed, stop the bot and rotate the token in the Developer
Portal. Do not write the token in the notes, Discord, or the tracker.

### 1.5 Prepare the starter pack

1. Make a ZIP with one empty module template and three to five samples.
2. Use only material that the group may share.
3. Keep the ZIP below 20 MiB.
4. Check that the module format is in the allowed file types.
5. In setup, choose "Starter pack type": "Module template + samples".
6. Keep "A pack is required before Round 1 opens" on. The app flags a new
   sample for host review. It does not reject the seed automatically.
7. On Mission control, in the "Round 1" card, choose "Upload the starter
   pack...". The app keeps the file on this computer and sends it to each
   participant by direct message.

The pack report is not shown in the seed intake in this build. If the pack
rules matter, listen to the seeds yourself. Write a finding if you need the
report.

### 1.6 Set the event settings

Open Setup. The wizard has four steps: "Basics", "Pack and files", "Groups",
"Review". Use these values for the beta.

| Setting | Choose | Why |
|---|---|---|
| Event name | A clear name, for example "Winter Swap Beta" | It appears in the host views and the reveal. Participants see track codes. |
| Mode | Classic | This runbook tests the classic loop. |
| Exchange rounds | Automatic | Full coverage: one exchange round for each other track. |
| Schedule visibility | Own assignments only (recommended) | Keeps the mapping hidden and reduces the information a participant must hold. |
| Participation | Full coverage (strict) | Every active person must be able to take every exchange round. |
| Fill-in flow | You appoint a person | The host keeps control. The fill-in test uses the "Assign a fill-in" dialog. |
| Fill-in edit window | 24 hours | One day to edit a rescued track. |
| Fill-in claim window | 6 hours | For chain and list offers. A host appointment uses its due time. |
| Starter pack type | Module template + samples | Tests the pack path. |
| A pack is required before Round 1 opens | On | Flags a new sample. Never rejects. |
| Allowed file types | Modules, audio, zip | The default. It matches the formats in the join card. |
| Round window | 48 hours (or 24 hours) | See 1.1. 48 hours lets an offer expire before the round closes. |
| Quiet hours | 22 to 08, local | Reminders wait at night. |
| Group suggestion | After Round 1 closes | The app chooses the group count and size after Round 1 closes. |
| Swap cadence | Every K rounds | The default plan. The rotation is Participants. |

The classic wizard does not show these settings. The build uses these
values:

- expiry protection: queue only. A classic expiry only records the pair.
- DM fallback: private thread, on in Settings.
- comments: note and questionnaire, host and reveal.
- final naming: last holder.
- reveal audience: whole server.

The app stores the host timezone when you create the event. Set the timezone in
Settings before you create the event. The event keeps its zone across a
daylight-saving change.

Read the Review step. Read every warning. Choose "Create event" when the shape
is correct. The choices lock when you start the event.

### 1.7 Rehearse the restore before the event

Do this before the real event has data. The drill proves the backup folder, the
check, the confirmation, and the bot restart. It also proves that the app can
replace event data.

1. Open Settings and scroll to "Backups and restore".
2. Choose "Choose folder". Choose a folder on another disk or a USB drive.
   - Do not choose the app data folder.
   - Do not choose a cloud-synced folder.
   - Keep one copy off this computer.
3. The status shows "Backups on" and the folder name.
4. Choose "Back up now". The "Backup history" list shows a complete backup.
   Write the time in the notes.
5. Create a throwaway event, for example "Restore drill - do not run". Set
   "Starter pack type" to "None". Do not invite anyone.
6. On Mission control, choose "Open Round 1". Set the Round 1 deadline. This is a
   state change after the backup.
7. Choose "Back up now" again if you want a second checkpoint.
8. Choose "Restore from a backup". The dialog "Restore from a backup" opens.
9. Choose the empty backup from step 4. Choose "Check backup".
10. Read the "Check result". It shows the event data and the number of files.
11. Type `RESTORE` in capital letters. Choose "Restore".
12. The dialog changes to "Backup restored". The bot is off. Choose "Reconnect
    bot". The app starts the bot again.
13. Confirm the result:
    - after the empty backup, the app has no event and shows "Set up Monsquaz
      Swap" with "Start setup";
    - after the second checkpoint, the throwaway event is back before Round 1;
    - if the app kept a recovery folder, choose "Open recovery folder" and
      confirm the replaced event data is there.
14. If the app refuses the empty backup, use the second checkpoint and keep the
    throwaway event. Write the reason. Create the real event next. The
    throwaway event stays in the database. Write a finding.
15. Write these values in the notes: folder, backup time, check result, restore
    duration, error codes, bot restart, and restore-check result.

If the app reports a newer app version, update the app and check again. Do not
restore a backup from a newer app version.

### 1.8 Brief the participants

Post the join instructions from Mission control. Choose "Copy join
instructions", then paste them in the announcement channel and pin the post.
The card is "Invite participants". It tells people to run `/swap join`.

Add these lines to the post:

- "Enable direct messages from server members. The bot sends your tracks in a
  DM."
- "Do not delete the bot DM. Run `/swap status` if you lose it."
- "Choose the first number for 'how many tracks you will edit'. It is the
  minimum for full coverage."
- "Run `/swap help` for the command list."
- "The reveal is on <date>. Do not share the track you edit."
- "The survey after the event is anonymous."

Brief the 2 or 3 instrumented volunteers in a private message. Do not tell the
other participants. The instrumented roles are in part 3.

### 1.9 Day-before checklist

- [ ] The installer and checksum are verified.
- [ ] The bot is online: Settings shows "Connected to Discord."
- [ ] The test DM arrived for the host and one participant.
- [ ] The announcement and reveal channels are different.
- [ ] The host channel is private.
- [ ] The backup folder is connected and the last backup succeeded.
- [ ] The restore drill passed.
- [ ] The starter pack is in the event.
- [ ] The Round 1 deadline is set and the join post is ready.
- [ ] The notes file is created:
      `node scripts/playtest-report.mjs --template > ~/monsquaz-playtest/notes.md`.
- [ ] The survey text is ready.
- [ ] The computer will not sleep during the event.
- [ ] The token is not in the notes, the screenshots, or the repository.

## Part 2: during the event

### 2.1 The daily loop

Check the app two times a day, at a fixed local time. A check takes about ten
minutes.

1. Mission control:
   - read the privacy line at the top;
   - read "Next call" and the consequence text;
   - read "Also waiting";
   - read "Event facts" and "Reveal estimate";
   - read "Recent activity".
2. Participants:
   - read "Active", "Ready", "Paused", and "Fill-ins";
   - scan for "expired offer" and "cooldown until";
   - this build does not set the "Message failure" mark. Use the audit log and
     the Discord thread for a delivery failure;
   - scan the Handoffs column.
3. Settings:
   - "Discord connection": the Gateway is "Online";
   - "Backups and restore": the status is "Backups on" and the last backup is
     recent;
   - "Bot lock": this computer holds the lock.
4. Discord:
   - the announcement channel: the bot posts and the schedule checksum;
   - the host channel: host alerts;
   - the announcement channel: fallback threads;
   - the reveal channel: keep it empty until the reveal.
5. Audit log: scan the entries since the last check. Write anything unexpected
   in the notes with the UTC time.

Do not run a second copy of the app. Do not start a second bot session.

### 2.2 When the bot is offline

1. Mission control shows "The bot is offline" or "The bot is reconnecting".
2. Wait for the backoff. The bot retries.
3. Do not start a second bot session.
4. A message that arrives while the bot is offline can be missing. After the
   reconnect, the bot reads its own DMs for a known participant. Ask the
   participant to send the file again if the bot does not confirm it.
5. If the outage is long, the queue can show "The bot was offline for ...".
   Choose "Extend by the outage length". Otherwise use "Extend 6 hours" or
   "Extend deadline". Write the reason and the outage length.

### 2.3 The decisions and where they are

| Situation | Where | Choices |
|---|---|---|
| A turn deadline passes | Mission control, "Next call" | "Extend 6 hours", "Mark missed", "Keep waiting" |
| A participant asks for more time | Mission control, "Next call" | "Approve N hours", "Refuse" |
| An offer expires | Mission control shows a fill-in card | No decision card in classic. Fill the gap or let the track pass unchanged. |
| A track has no holder | Mission control, "Track X needs a fill-in" | "Appoint a fill-in", then "Offer to <name>", "Start list", "Pass unchanged" |
| A late seed arrives | "Round 1" card | "Accept seed", "Decline" |
| The Round 1 deadline passes | "Round 1" card | "Close Round 1", then confirm. Close Round 1 also closes joining (D-122). |
| Round 1 is closed | Schedule view | "Generate plan", then "Lock schedule" |
| A round is ready | Mission control, quiet "Next call" | "Open Round N" |
| The round deadline must move | Rounds card header | "Extend deadline", then "Extend deadline" |
| The event is complete | Mission control, then the dialog | "Reveal event" in the quiet card, then "Reveal event" in "Publish the reveal?" |
| Data must be restored | Settings, "Backups and restore" | "Restore from a backup", "Check backup", `RESTORE`, "Restore" |

Rules for every decision:

- Read the consequence text before you choose.
- The app never opens a round by itself. A first extension of 6 hours or less
  is automatic. Every other extension needs you.
- "Mark missed" cannot be undone. The pair counts as seen.
- A no-repeat rule applies to a rescue. Do not offer a track to a person who
  already saw it.
- Write the reason for an override in the notes and in the audit when the app
  asks.
- Do not open the next round while a fill-in offer or a fill-in turn is active.

The "Review expiry" dialog is queue-only in this build. A classic event never
shows it.

### 2.4 Protect anonymity

- Do not post the mapping, a seed owner, a track title, or a comment before the
  reveal.
- Keep the host channel private.
- Choose "Hide names" in the Reveal view before you share the screen.
- Check the privacy line on Mission control. "Open schedule" shows who edits
  which track. It never shows seed owners, titles, or comments.
- Do not quote a participant DM in the announcement channel.
- The server moderators and Discord are outside the anonymity boundary. Say
  this to the participants.

## Part 3: the instrumented checklist

Stage each scenario at the round in the table. Use track codes in the notes,
not participant names. Give each participant a code, for example P1 to P12.

Cast for the beta:

| Code | Role | Round |
|---|---|---|
| P1 | Skips a pre-claim offer | R2 |
| P2 | Lets an offer expire | R2 |
| P3 | Asks for an extension | R3 |
| P4 | Sends a late seed | after the Round 1 deadline |
| P5 | The host adds P5 as a fill-in | after Round 1 closes |
| P6 | Blocks DMs from the server | from R2 |
| P7 | Loses the bot DM or changes device | R2 |
| P8 | The host runs the restore | R3 |
| Others | Normal play | all rounds |

The eight scenarios are also the checklist in `scripts/playtest-report.mjs`.
Write `Result: PASS`, `Result: DIFFERS`, or `Result: NOT RUN` for each one.

### 3.1 One pre-claim skip

Stage: P1 receives an offer in R2. P1 presses "Skip" before "Claim".

Expected host screen:

- Mission control shows "Track <code> needs a fill-in" in "Next call".
- The consequence: "Appoint a fill-in to edit the track in this round. Without
  one, the track passes on unchanged when the round closes."
- Participants shows P1 as "Ready" and no "expired offer".
- This build may write no audit entry for the skip. Write what you see. A
  missing entry is a finding.

Expected participant DM:

- "You skipped track <code>. Someone else gets it."

If it differs, write down the exact host card and the exact DM. Also write
whether the track was offered to P1 again. Check whether P1 got the same
track in a later round. That is a no-repeat break.

### 3.2 One expired offer

Stage: P2 receives an offer in R2 and does not claim it before the R2
deadline. The offer expires at the round deadline. Do not open R3 until you
record the expiry.

Expected host screen:

- The current round shows a gap for the track, and Mission control shows
  "Track <code> needs a fill-in".
- The audit log records "Offer expired".
- Participants shows no "expired offer" mark and no cooldown. A classic expiry
  only records the pair in this build.
- The app does not open an "Expiry decision" card in classic.

Expected participant DM:

- No DM in this build. A classic expiry sends no message to the participant.
  Write a finding.
- `/swap status` shows no open offer for P2.

If it differs, write down whether the app opened a decision or sent a DM.
Write whether the track was marked seen and whether the pair was re-offered.
Record the exact text.

### 3.3 One extension

Stage: P3 claims a track in R3. P3 runs `/swap extend` in the server. The bot
sends three buttons. P3 presses "12 more hours". A first request of 6 hours or
less is automatic, so use 12 hours to reach the host.

Expected host screen:

- Mission control shows "<name> asked for 12 more hours" in "Next call".
  The item kind is "Extension".
- The choices are "Approve 12 hours" and "Refuse".
- After "Approve 12 hours", the decision leaves "Next call". The audit log
  records "Extension approved". The Rounds card counts do not change.

Expected participant DM:

- After `/swap extend`: "Pick how much more time you need for track <code>."
- After the choice: "You asked for 12 more hours. You get a message here when
  the host decides."
- After the approval: "The host approved your extension for track <code>. New
  deadline: <t:...>."

If it differs, write down: the button labels, the approved hours, the deadline
the participant saw, and whether the host could refuse.

### 3.4 One late seed

Stage: P4 does not join before the Round 1 deadline. During R1, P4 runs
`/swap join` and sends one seed in the DM. The host must not close the round
yet.

Expected host screen:

- The "Round 1" card shows "<name> sent a late seed". Accept it before you
  close Round 1.
- The choices are "Accept seed" and "Decline".
- "Close Round 1" is disabled while a late seed waits.
- After "Accept seed", the seeded count and the track count change. Read the
  seeded count and the event length again before you lock. Generate the plan
  after the lock.
- The audit log records "Late seed accepted".

Expected participant DM:

- When the seed arrives: "Your seed arrived after the deadline: `<file>`. The
  host must approve it. You get a message here when the host decides." No
  participant message shows a track code (D-113).
- After "Accept seed": the bot says that the seed is in and that the person is
  in the swap, with the claim count.
- After "Decline": "The host could not add your seed. You can still get a track
  to edit later. It arrives here."

If it differs, write down: the late-seed card, the feasibility message, the new
track count, the new round count, and the participant DM.

### 3.5 One fill-in

Stage: P1 skipped in R2. P5 is a fill-in that the host added on the People
page. A signup with no Round 1 track leaves the event when Round 1 closes
(D-117). The host appoints P5 to P1's track.

1. In "Next call", choose "Appoint a fill-in".
2. The dialog "Assign a fill-in" opens. Read the target: Round, Track, Holder,
   Round deadline.
3. Choose P5. The tier shows "Dedicated fill-in".
4. Keep the default "Due time". The help says it is the later of the round
   deadline and the fill-in edit window.
5. Choose "Offer to <name>". For the host-list flow, the button is "Start list".
6. If no one is eligible, choose "Pass unchanged". Do not force a repeat.

Expected host screen:

- The queue item disappears.
- After P5 claims, Participants shows P5 with the handoff count.
- The audit log records "Fill-in offered".
- The Reveal view later marks the turn as a fill-in.

Expected participant DM:

- "Track <code> is available. Claim before <t:...>."
- After "Claim": "Track <code>. Your turn: edit it and send the file back here
  before <t:...>."

If it differs, write down: the eligible list, the tier labels, the due time, the
claim window, and whether the participant could claim.

### 3.6 One participant with DMs blocked

Stage: P6 turns off direct messages from the server before R2. The bot sends
P6's R2 offer.

Expected host screen:

- Settings shows "Private-thread fallback" on.
- A private thread named "Monsquaz Swap delivery" appears in the announcement
  channel.
- P6 is added to the thread.
- The audit log records `delivery.fallback`.
- The People row has no delivery mark in this build. The thread and the audit
  entry are the evidence.

Expected participant DM or thread:

- The offer arrives in the private thread, with "Claim" and "Skip".
- After "Claim", the track file arrives in a private thread. Record whether the
  bot reuses the first thread or opens another one.
- If the participant cannot see the thread, the fallback did not deliver. This
  is a finding. Send the file by hand and record it.

If it differs, write down where each message appeared. Write whether P6 saw
each thread. After P6 turns DMs back on, record whether later messages use the
DM or a thread. Record the exact audit entry.

Also test the other setting for one round. Turn "Private-thread fallback" off
and send one message to P6. The failure appears at once. This build does not
set the "Message failure" mark. Read the audit entry `delivery.failed` and the
host alert. Write a finding if the mark is missing.

### 3.7 One lost DM or lost account access

Stage: P7 deletes the offer DM, or signs in on a new device where the DM is not
present. A password reset is Discord's job. The app has no account and no
password. The test is the recovery path, not the password.

Expected host screen:

- Participants still lists P7.
- There is no "Resend" control in the app.
- The offer expires at the round deadline. The host fills the gap or lets the
  track pass. There is no per-person resend.
- This build may write no audit entry for the offer. The DM is the evidence.
  Write a finding if you need a send record.

Expected participant DM:

- P7 runs `/swap status` in the server. The bot replies in a DM: "You have
  edited N tracks. Open offer: track <code>, claim by <t:...>." plus the track
  list.
- If the offer expired, the status has no open offer.
- `/swap help` gives the command list.
- After the reveal, `/swap verify` sends `verify.txt` again. A lost DM is not
  queued. The person runs the command again.

If it differs, write down: whether P7 found `/swap status`, the exact status
text, whether P7 expected a resend, and whether the deadline was lost.

### 3.8 One mid-event backup and restore

This is the most disruptive step. Run it once, at a round boundary, and warn
the group. Anything that happens after the backup is lost.

Stage: at the end of R2, before R3 opens.

1. Open Settings, "Backups and restore". Choose "Back up now". Write the time
   and the backup entry in the notes.
2. Open R3 on Mission control. The bot sends the R3 offers. Wait five minutes.
3. Choose "Restore from a backup". Choose the backup from step 1. Choose "Check
   backup". Read the "Check result" and the staleness warning.
4. Type `RESTORE`. Choose "Restore". The bot stops.
5. Choose "Reconnect bot". The restore check starts. The card shows "Restore
   check running. The bot reads its own DMs to find each track that it sent
   after the backup. It sends nothing until the check ends."
6. Wait for the check. The card shows the summary, or an error code. If it
   stops, read the message and use "Send to the others" only after you read the
   warning.
7. Open R3 again. Check that the people who received an R3 offer before the
   restore do not receive the same track again.

Expected host screen:

- "Backup restored". "The bot is off."
- "Reconnect bot".
- The restore check card, then a summary or an error code.
- The R3 state is before the R3 open. You must open R3 again.
- People and the audit log match the backup time, plus the restore entries.

Expected participant DM:

- The old R3 offer stays in the DM. It is no longer valid. If the old offer
  still works, write a finding.
- A button or a command during the check gets "The bot is checking its
  messages. Try again in a few minutes."
- After the restore and the reopen, the participant gets either no duplicate or
  a new offer for a different track.
- A claim on the old offer can get "That offer is no longer open." or "That
  offer does not belong to you."

If it differs, write down the backup time, the restore time, and the check
result. Record the staleness text. Write whether a track was sent twice and
whether a claim was lost. Record the exact participant error.

## Part 4: after the event

### 4.1 Before the reveal

1. Open the Reveal view. It is the "Reveal show" and it is host-only until you
   publish.
2. Check the Album order. It is the running order for the stream.
3. Check every track:
   - "Listen": R1 seed and Final;
   - "Versions": every version and the gaps;
   - "Credits": seed owner and contributors;
   - "Comments and answers".
4. Set a missing title in "Host tools". Redact a comment that must not be
   public.
5. Choose "Hide names" before you share the screen. The app replaces names with
   role labels. The host tools are hidden. Comment text stays as written.
6. If the publish is blocked, the dialog shows "The reveal is still blocked."
   Use "Go to mission control" to resolve the open assignments. Then publish
   again.
7. Make a final backup before the reveal.

### 4.2 Publish

1. On Mission control, choose "Reveal event". Confirm in "Publish the reveal?".
2. Or publish in the Reveal view: "Publish reveal", then "Publish reveal" in
   "Publish the reveal?".
3. The bot writes the credits, titles, comments, and statistics to the reveal
   channel.
4. Check the reveal channel. Check the read-only show.
5. Choose "Show names" only after the stream ends or when the screen is not
   shared.

### 4.3 Export and archive

1. In the Reveal view, choose "Export ZIP". Choose a save location.
2. The ZIP contains the final track files, `credits.json`, `README.txt`, and
   `verify.txt`. It does not contain personal keepsakes.
3. Keep one copy of the ZIP off this computer.
4. There is no runbook export. If you need a running order, copy the Album order
   from the Reveal view before you close the show.
5. Tell participants to run `/swap verify` if they want the schedule seal.
6. Keep the reveal channel post and the join post for the notes.

### 4.4 Capture feedback

1. Post the survey (part 5) in a private thread or an anonymous form. Do not
   collect names.
2. Give people three days to answer.
3. Hold a 30-minute debrief with the second pair of eyes and the instrumented
   volunteers. Ask what they expected, not only what failed.
4. Fill the notes file for every scenario. Run:
   `node scripts/playtest-report.mjs ~/monsquaz-playtest/notes.md`
5. Turn each observation into one issue with the template in part 6.
6. Decide the next step for each finding: fix before the next beta, accept, or
   reject with a reason.
7. Write a short beta summary for the owner. Include the event shape, the
   duration, the number of decisions, the findings, and the survey counts.

### 4.5 Data and retention

- Settings keeps files for the number of days in "Keep files for".
- The app has no event delete or archive control in this build. The event stays
  at the reveal.
- The app has no participant export or delete button in this build. Record a
  request and follow `docs/PRIVACY.md` after the beta.
- Delete the notes' raw DMs after the debrief. Keep the UTC times, the screens,
  and the codes.

## Part 5: participant survey

Post this text. Keep it anonymous. Do not ask for a name, a Discord id, or a
track title.

```text
Monsquaz Swap beta survey (5 questions)

1. At each stage, did you know what to do next?
   1 = never, 5 = always

2. Which instruction or screen was least clear?
   (one or two sentences)

3. Before the reveal, how sure were you that nobody could learn who made a
   track?
   1 = not sure, 5 = very sure

4. Did anything you saw hint at who made a track before the reveal?
   No / Maybe / Yes. If yes, what did you see?

5. Where did you get stuck, and how did you get out of it?
   (one or two sentences)

Thank you. Do not include names, user ids, or DM screenshots.
```

Use the answers as counts. Quote a sentence only with permission. Do not put a
participant name in the tracker.

## Part 6: findings template

One observation becomes one tracker issue. Do not combine two findings.

```text
Title: [playtest] <area>: <what happened>
Kind: bug (or chore for a documentation gap)
Severity:
  S1 - blocks the event, loses data, or breaks anonymity
  S2 - wrong state, a duplicate track, a lost claim, or a broken promise
  S3 - confusing but the host found a workaround
  S4 - copy or cosmetic
Scenario: <1 to 8 from part 3> and <feature file, if known>
Expected:
Actual:
Evidence:
  - UTC time and app version:
  - screenshot path:
  - audit log entry:
  - Discord message link (ask permission first):
  - participant code (P1, P2, ...):
Reproduce:
Proposed next step:
```

File the issue with the tracker CLI:

```bash
./bin/project issue add \
  --title "[playtest] <area>: <what happened>" \
  --kind bug \
  --description "<expected, actual, evidence, scenario>" \
  --label playtest
./bin/project issue note add MSW-### --kind finding \
  --body "Evidence: <screenshot path and UTC time>"
```

If the tracker refuses the label, omit `--label` and write "playtest" in the
description.

Redact before you file:

- no bot token;
- no Discord user id;
- no participant name or DM text;
- no absolute path with a user name;
- no track title before the reveal.

Feature files for the scenario field:

| Scenario | Feature |
|---|---|
| Skip | `specs/features/fill_ins.feature`, `specs/features/core_invariants.feature` |
| Expired offer | `specs/features/deadlines_and_extensions.feature` |
| Extension | `specs/features/deadlines_and_extensions.feature` |
| Late seed | `specs/features/join_and_seed.feature` |
| Fill-in | `specs/features/fill_ins.feature` |
| DMs blocked | `specs/features/delivery.feature` |
| Lost DM | `specs/features/delivery.feature` |
| Restore | `specs/features/ops.feature` |

## The notes file

Create the notes file before the event:

```bash
mkdir -p ~/monsquaz-playtest/screens
node scripts/playtest-report.mjs --template > ~/monsquaz-playtest/notes.md
```

Fill the fields after each scenario. The report prints the gaps:

```bash
node scripts/playtest-report.mjs ~/monsquaz-playtest/notes.md
```

The script exits with status 1 while a scenario is not covered. It reads the
Markdown only. It does not read the event or connect to Discord. Keep the
notes outside the repository. The notes can contain screenshots with display
names.
