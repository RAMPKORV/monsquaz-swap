# Privacy

The host is the data controller for their event. The app is a local tool. The
project does not operate a server and does not receive event data.

## Data the app stores

| Data | Why | Where |
|---|---|---|
| Discord user ID | identity, assignments, credits, audit | SQLite |
| Display name snapshot | credits and host recognition | SQLite |
| Timezone field | none; the bot does not ask for it (D-117), and Discord shows each time in the local zone of the reader | SQLite |
| Event role and status | scheduling | SQLite |
| Step in choice | fill-in order (D-123) | SQLite |
| Late mark of a turn | host review (D-123) | SQLite |
| Seed and submitted files | the event itself | local library |
| File hash, size, extension | integrity and dedup | SQLite |
| Assignment, offer, claim, skip | event state | SQLite |
| Turn notes and host comments | reveal and host review | SQLite |
| DM channel ID and message cursor | delivery and recovery | SQLite |
| Audit entries | accountability | SQLite |
| Local logs | support and debugging | local log files |
| Pack report | host review | SQLite |
| Bot owner Discord ID and name | default recipient of the setup test message | `host-settings.json` |

The app does not collect email, phone, IP address, payment data, or precise
location.

## File links

A participant can send a direct download link instead of a file (D-120). The
host computer downloads the file. The server of the link therefore sees the
IP address of the host computer and the time of the download (D-121). The bot
downloads a link only for a participant with a turn that takes a file, or
while Round 1 is open, so a stranger cannot make the host computer contact a
server. Any other link gets the answer that an attached file gets, and the
bot downloads nothing (D-122). The app
stores the file bytes and the link host in the audit log. It does not store
the full link.

## Purposes

- run the event and deliver files;
- compute and validate the schedule;
- send reminders and handle deadlines;
- produce credits, comments, and the reveal;
- recover from outages and mistakes;
- keep an audit trail of host actions.

## Retention

| Data | Default |
|---|---|
| Active event data | until the event is archived or deleted |
| Archived event | until the host deletes it |
| Backups | newest 20 state-change and manual backups and newest 14 daily backups; the host can delete every backup for every event |
| Local logs | 30 days, then rotated |
| Transient DM payloads | dropped after ingest |
| Public reveal package | controlled by the host |

The host can change the archive retention. The app must show the current
retention and the backup age. The app removes each backup file that no kept
backup refers to. Backups never hold the bot token. The host can delete every
backup for every event. The app keeps the bot token in the operating system
keychain during a restore.

## Export and delete

- A participant can request an export of their records and submitted files.
  The export is a ZIP with `participant.json`, a README, and the original files
  that participant submitted. It does not contain another participant's rows
  or files.
- A participant can request deletion. The app replaces the Discord user ID and
  display name with a per-event salted tombstone, removes future plan rows,
  keeps past credits and event files, and appends a hash-only audit entry.
  An active assignment blocks deletion until the host resolves it.
- The host can delete one event from this computer. The delete removes the
  event database rows, every stored version, the previews, and the app's own
  recovery copies. A file that another event also uses stays. The backup
  folder that the host selected is an export and stays. The host can delete
  the event while Round 1 is open and people can still join, after a confirm.
  The app refuses the delete while a later round is open or while an offer is
  live, and it names the action that resolves each block. One audit entry
  survives the event and it names no participant.
- The app reports what it removed and what it kept.
- The bot owner ID and name are host setup data, not participant data. They
  identify the owner of the bot application, which is usually the host. The
  participant export and the participant deletion read SQLite only, so they do
  not include or change these two values. **Remove connection** in Settings
  deletes them. Backups do not contain `host-settings.json`.

## Telemetry

- No analytics.
- No crash reporting by default.
- A host can export a diagnostics bundle. The bundle contains logs and system
  information. It must not contain the bot token, the author mapping, or
  absolute participant paths.
- Telemetry stays off unless the host explicitly opts in in a future version.

## Discord

Discord processes messages, attachments, IDs, and metadata under its own
privacy policy. The app cannot control Discord's retention or access.

- Server admins can read public channels and private threads.
- Discord staff can access platform data.
- A DM is private from other participants, not from Discord.
- The bot has no privileged intents and does not read public message content.

## Anonymity limits

- Participants are anonymous from each other until the reveal. The open
  schedule is the one exception: when the host turns it on, participants see
  who works on which track (D-114).
- The app does not record consent at join. Consent at join is on the roadmap
  (D-120); the host gets consent outside the app, for example in the server
  rules.
- The host can see the mapping. Co-hosts will see it too (decided, building in MSW-117).
- The host machine, Discord, and server admins are outside the anonymity
  boundary.
- Small events and distinctive musical style can reveal identity by inference.
- The rules must state these limits.

## Album content

- Participants keep authorship of their contributions.
- The app sets no album license. The album license line is on the roadmap
  (D-120). The host states the license outside the app.
- The export credits the participants.
- The host must have permission to distribute any samples or third-party
  material in the album.

## Minors

Discord requires users to meet its minimum age. The host must follow local law
and Discord policy. The app does not verify age.

## Security

See `SECURITY.md` and `ai-rules/SECURITY.md`.

## Contact

For a privacy question about a specific event, contact the host of that event.
For a question about the app, use the repository security/contact channel.
