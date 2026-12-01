# Host runbook

Use this file to run a real event. The app guides you, but this is the checklist.
For the first instrumented beta after the release, use `docs/PLAYTEST.md`.

A step marked **Not built yet** describes a decided capability that the app
does not have. Do not rely on that step. Use the workaround in the same step.

## 1. Install

1. Download the Windows NSIS installer or the Linux `.deb`/AppImage from
   GitHub Releases.
2. Windows is unsigned. SmartScreen shows "Unknown publisher". Verify
   `SHA256SUMS` before you run the installer.
3. Open the app. Keep it running for the event.

## 2. Connect the bot

1. Create a Discord application and bot in the Developer Portal.
2. Copy the bot token.
3. Paste the token into the setup wizard. The app validates it and shows the
   bot name.
4. Invite the bot with the generated link. Use the minimum permissions.
5. Turn off "Public Bot" for a private host bot.
6. Map the announcement, chat, reveal, and help channels.
7. Send the test DM. Fix your own DM settings if it fails.

The app stores the token in the OS keychain. It never shows the token again.

## 3. Create the event

1. Choose a preset or start custom.
2. Set the mode: classic or async.
3. Set the length. Default: N-1 for classic; N-1 for async up to 12, then 6–8.
4. Attach the host pack. It is a module template with samples.
5. Set the allowlist. Default: modules, audio, zip.
6. Set deadlines, claim window, release time, and reminders.
7. Choose anonymity and reveal settings.
8. Read the warnings. Accept or change the plan.
9. **Not built yet:** the host dry run. Use `swap-sim` from a development
   checkout, or skip this step.

## 4. Seed phase

1. Post the join announcement. Pin it.
2. Tell participants to enable DMs from server members.
3. **Not built yet:** the DM risk list. Use the test DM in setup and ask
   participants to open their DMs.
4. **Not built yet:** the pack report in seed intake. Listen to each seed if
   the pack rules matter.
5. Remind non-seeders before the seed deadline.
6. Close joining. Unseeded signups become fill-ins by default.

## 5. Schedule

1. Generate the schedule.
2. Read the feasibility, overcrowding, group, and fun warnings.
3. Preview the schedule as a participant.
4. Edit only with a reason. Hard invariants are blocked.
5. Lock and commit. The bot posts the commitment.
6. Keep the commitment message. You need it at reveal.

### Handover sheet

1. Select **Handover sheet** on Mission control or Schedule.
2. Select **Save CSV** for a spreadsheet or **Save printable page** for a
   paper copy.
3. Use the sheet at any time. Before the lock it shows the planned cells.
   During the event it shows the actual holder.
4. Keep one copy offline. The sheet rebuilds the event if a ZIP is lost.

The last three columns are the change summary. Only the host sees it before
the reveal. A participant message never has it.

The sheet has one row for each track and round. A gap row has no holder. A
fill-in row names the fill-in and sets `fill_in` to `yes`.

The CSV columns are, in order:

| Column | Meaning |
|---|---|
| `round` | The round. R1 is the seed round. |
| `track_code` | The track code. |
| `title` | The title, when the host set one. |
| `holder` | The person who holds the cell now, or the planned person. |
| `planned_holder` | The planned person, when the plan has a cell. |
| `status` | planned, offered, claimed, submitted, skipped, or gap. |
| `fill_in` | yes when the holder is a fill-in or not the planned person. |
| `deadline_utc` | The turn deadline in UTC. |
| `file_sha256` | The SHA-256 of the delivered file. |
| `version_count` | The file version at this cell. The seed file is 1. |
| `length` | The length of the file as `m:ss`. Empty when the app did not measure it. |
| `change` | What the edit changed: the length, the samples, and the patterns. `not measured` when the app has no facts for the file. |
| `new_names` | The sample names and instrument names that are new in this file. Read them: a name can give a person away. |

The event block before the table names the event, the mode, the commitment,
the schedule version, and the export time. The CSV uses UTC and a fixed
column order. The printable page uses the host time zone and landscape
pages. It has no script.

## 6. Active event

### Every release window

1. Check the bot is online.
2. Check the pending offers and claims.
3. Let the two waves run.
4. Help anyone who did not receive the offer.

### Deadlines

1. The bot sends reminders and a decision card.
2. Decide: extend, skip, reassign, or wait.
3. Do not auto-advance. The host owns the decision.
4. Record the reason for an override.

### Skips and fill-ins

1. A skip returns the track unchanged.
2. If a fill-in is eligible, offer the slot.
3. If no fill-in is eligible, classic passes the track; async returns it to
   the pool.
4. Never repeat a track to the same person to rescue a slot.

### Bot offline

1. The app shows the outage.
2. Participants can still send DMs; the bot recovers them on reconnect.
3. Do not start a second bot session.
4. Extend deadlines by the outage duration if needed.

## 7. Reveal

1. **Not built yet:** the runbook export. Write the running order by hand.
2. Open the presenter window. Turn on stream-safe mode.
3. Run the release stream. Show the lineage, play R1, then the final.
4. Finish the stream.
5. Press Reveal. The app publishes to the whole server.
6. Verify the credits, comments, schedule, and album links.
7. Export the reveal ZIP. **Not built yet:** the personal keepsakes.
8. Send the album link and the runbook.

## 8. Incidents

| Incident | Action |
|---|---|
| Token leaked | Rotate the token. Stop the bot. Follow the security policy. |
| File is malicious | Do not distribute it. Warn recipients. **Not built yet:** quarantine in the app. |
| Schedule is infeasible | Before the start, use the planner's group repair. **Not built yet:** replan after the start. |
| Too many dropouts | Use fill-ins. Move the round deadline. **Not built yet:** event pause (MSW-113, D-055) and active-phase regrouping. |
| Data loss | **Not built yet:** automatic backups and the restore wizard (MSW-115, D-057). Until then, close the app and copy the app data folder by hand before each round. |
| Participant harassment | Stop the event. Preserve evidence. Remove the person. |
| Accidental reveal | Stop. Tell the participants. Record what happened. Do not amplify. |

## 9. After the event

1. Publish the album and credits.
2. Export the archive.
3. Delete or retain data according to your privacy note.
4. Ask for feedback. Record what you would change.
5. Close the event.

## 10. Backups

1. Open Settings. Choose "Backups and restore".
2. Choose a backup folder on another disk or a USB drive.
3. Do not choose the app data folder. The app data folder does not survive a disk loss.
4. Do not choose a cloud-synced folder.
5. The app writes a backup record before each event state change and once a day while the app runs.
6. A backup record holds participant data, stored track files, and the audit log. It never holds the bot token.
7. The app keeps the newest 20 state-change and manual backups and the newest 14 daily backups.
8. Keep one copy of the backup folder off this computer.
9. If the last backup failed, connect the drive and choose "Back up now".
10. Choose "Restore from a backup" to start a restore.
11. Choose a backup. Choose "Check backup". Type `RESTORE` in capital letters.
12. The app stops the bot and replaces the event data. It keeps the replaced event data in a recovery folder.
13. Choose "Open recovery folder" to see the replaced event data.
14. The bot token stays in the operating system keychain. Choose "Reconnect bot" to start the bot.
15. An older backup removes the audit entries that came after it. The check result names the number of entries. Restore only if you must.
16. After a restore of an event that is not revealed, the bot sends nothing until the restore check ends. The check starts when the bot starts.
17. The bot reads its own DMs and private delivery threads back to the backup time. It marks each track that it sent after the backup as seen. It sends nothing during the check. A button or a command gets the answer "The bot is checking its messages. Try again in a few minutes."
18. A participant file from after the backup stays in the DM. The bot reads it again when the turn is open. Otherwise the host decides.
19. The Backups card shows the result. The host channel gets one summary.
20. If the bot cannot read Discord, the card shows why. Check the bot connection, or send to the others. If the card says that the bot is not the bot from the backup, use the bot token from the backup.
21. Choose "Send to the others" and confirm to let the bot send to every participant whose DMs it read. Each other participant stays paused until a read succeeds, or until you remove that participant in People. The audit log records the choice.
22. Choose "Delete" on an incomplete backup to remove it from the folder. Choose "Delete all backups" and type `DELETE` to delete backups for every event.
23. The bot lock stops two computers from running the bot for the same data folder.
24. If the app shows "Another computer", stop the bot on that computer. Choose "Take over" and type `TAKE OVER`.
25. The bot lock clears 5 minutes after the last check. Choose "Check bot lock" to check again.
26. Test a restore before the first real event.
