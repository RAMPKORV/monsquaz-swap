# Event settings

This file lists every event setting that exists, each one time (D-118). Each
row gives the default, the values that the app accepts, and when the host can
change the setting. All instants are UTC in the database and local in the UI.
The queue release time is a wall-clock time in the host IANA zone (D-042).

The section "Fixed behaviour" lists rules that have no setting. Do not add a
row for a rule that the code does not read.

## When a setting can change

The engine has three lock states (MSW-202):

- **Open** (Draft and Signup): the host can change every setting.
- **Roster locked** (Schedule review, Active, Paused): the host can change some
  settings. These are the round length, the final round length, the claim
  window, the extension policy, and the auto-skip grace. The claim window
  stays open only until the event starts.
- **Revealed**: the host can change no setting.

The engine refuses a locked change with one sentence that names when the
setting locked. Each changed setting writes one audit entry.

The app never accepts a change that breaks stored data:

- The rounds cannot go below the planned rounds or the opened rounds.
- The mode cannot change when a seed exists.
- The file formats cannot change when a file is stored.
- A change to the mode, the rounds, the groups, the rotation, or the
  participation clears a plan that is not locked. The host generates the
  schedule again.

## Settings

| Setting | Default | Values | Can change |
|---|---|---|---|
| Event name | `Monsquaz Swap <n>` | Free text, not empty | Open |
| Mode | Classic | Classic (rounds); Queue. The host picks the mode | Open; not after a seed exists |
| Rounds | Automatic: every person can edit every other track (`N-1` exchange rounds) | Automatic, or a number of exchange rounds. Round 1 is the seed round and is not counted here | Open; never below the planned or opened rounds |
| Round length | 24 hours | Above zero, at most 336 hours. In classic mode at least the claim window | Open and roster locked (rounds that did not open) |
| Final round length | Same as the round length | Same as the round length, or a number of hours above zero. A stored value stays | Open and roster locked (until the final round opens) |
| Claim window | 24 hours | Above zero | Open; roster locked until the event starts. The queue keeps it until the queue starts (D-033) |
| Claim reminder (queue) | 12 hours after the offer | Off, or a time before the end of the claim window. A classic event keeps no reminder | Open |
| Extension policy | Always ask the host | Always ask the host; approve the first 6 hours at once | Open and roster locked |
| Auto-skip grace | Off | Off, or 1 to 336 hours | Open and roster locked |
| Participation | Strict | Strict (full exposure); Flexible (earliest rounds, with gaps for the host to fill) | Open |
| Schedule visibility | Hidden (own turns only) | Hidden; Open (assignments only, D-045) | Open |
| Group mode (classic) | Lookup | Lookup; single group; manual | Open |
| Group count (classic) | From the lookup | 1 to 4. Manual mode only | Open |
| Group size (classic) | Balanced | 2 to 20. Manual mode only | Open |
| Rotation (classic) | Participants | Participants; track pools; merge and re-split. The app refuses rotate both (D-012) | Open |
| Scheduler (classic) | Balanced | Balanced; random matching; cyclic. Event settings API only | Open |
| Claims per person (queue) | From the participants | 1 to 40, below the track count | Open |
| Release time (queue) | 18:00 | Any `HH:MM` in the host IANA zone | Open |
| Host time zone | Not set: the release uses UTC | Any IANA zone | Open |
| Fill-in flow | Host appoints | Host appoints; auto chain; host list | Open |
| Fill-in claim window | 6 hours | 1 to 48 hours | Open |
| Fill-in edit window | 24 hours from the claim | 1 hour to 14 days | Open |
| Status post | On | On; off | Open |

Rules for the settings:

- **Rounds.** The `rounds` key stores the exchange rounds only. The total is
  the exchange rounds plus Round 1. Round 1 is a normal round (D-116). The host sets its
  deadline when Round 1 opens.
- **Round length after the lock.** A new length must hold the phase chain of a
  round (MSW-114). The change applies to every round that did not open. Each
  affected deadline moves by the same delta. The host picks one reason from a
  short list. The app writes one audit entry and one announcement.
- **Final round length.** An empty value follows the round length. A change
  moves the planned deadline of the final round. After the final round opens,
  the length cannot change.
- **Extension policy.** The participant can ask for 1, 6, or 12 more hours, at
  most 2 times for one turn. With "Always ask the host", every request goes to
  the host. With "Approve the first 6 hours at once", the app approves the
  first request of up to 6 hours on a claimed turn at once. The host is told.
  Every later request goes to the host.
- **Auto-skip grace.** This is the one host-chosen exception to invariant 5,
  "no silent auto-advance" (D-117). When the host sets a grace, the bot skips
  a claimed or overdue turn that many hours after its deadline. The skip
  counts as seen, like a skip after a claim. The host gets one notice and the
  person gets one DM. In queue mode the skipped track goes back to the queue
  (D-120). A paused event skips nothing. When the grace is off, every missed
  turn waits for the host, in rounds mode and in queue mode. When the host
  turns auto-skip on after the lock, it acts only on deadlines that pass after
  the change. A turn that was overdue before stays with the host. An approved
  extension gives a new deadline, and auto-skip acts on it.
- **Participation.** Strict participation needs every claim cap to cover every
  exchange round. The host can raise one claim cap during schedule review. The
  raise writes one audit entry.
- **Schedule visibility.** Open schedule shows which person edits which track
  in each round. It never shows seed owners, titles, or notes before the
  reveal (D-045).
- **Release time.** The host sets the time before the queue starts. A time in a
  spring-forward gap moves forward by the gap width. An ambiguous time uses
  the earlier offset. The second wave is two hours after the first.
- **Fill-in flow.** The bot offers a stranded slot to one person at a time.
  Tier 1 is a dedicated fill-in that the host added. Tier 2 is a seeded
  person who submitted their own turn in the round. Inside a tier, the app
  ranks first the people who pressed Step in on their track card (D-123).
  Then it ranks by fewest expired offers, fewest edits, and a stable hash.
  A second press of Step in removes the opt-in. An auto chain stops after 3 offers and opens a host decision.
  A host list has no size limit (D-070).
- **Status post.** One message in the announcement channel, edited in place. It
  shows the phase, the counts, and the next deadline. It never names a person,
  a track, or a title.

## Fixed behaviour

These rules have no setting (D-117, D-118):

- **Joining.** Anyone in the server can join, and the host can add a person.
  There is no participant cap and no waitlist.
- **Block scope.** A block covers the event in hand by default. The host can
  choose every event (D-125). A block covers every linked account.
- **Pause.** A pause freezes automatic offers, releases, reminders, and
  manual fill-in appointment (D-125). A paused event takes no new offer.
- **Round 1.** Round 1 uses the round length. It needs at least 2 tracks. A
  late Round 1 track waits for host approval until the host closes Round 1,
  in both modes. A running queue takes no new seeds.
- **A signup with no Round 1 track.** The roster lock drops the signup. The bot
  sends one DM: "Round 1 closed without your track, so you are not in this
  swap. Ask the host if you want to help." The host can add the person again
  as a fill-in.
- **Mode.** The host picks the mode. There is no size rule and no overcrowding
  warning.
- **Queue start.** The queue starts with the tracks that arrived. There is no
  expected-tracks number (D-122). A track whose owner left still goes round.
  An active participant with no track blocks the start; the host removes the
  person or reopens joining.
- **Queue stop.** The host can stop the queue from Mission control or the
  blocked reveal card (D-125). The stop sends no new offers. It tells each
  person with an open turn, and it reports the open turns and the tracks that
  are still out. It also asks each track's final editor to name the track
  with a 24-hour deadline. A missing title does not block the reveal.
- **Queue titles.** A queue has no plan, so the final editor of each track
  names it when the queue stops or finishes (D-125). The final editor can
  change the title until the reveal, and the audit log records each change.
- **Away dates.** Only rounds mode has away dates, and only before the roster
  lock. A person gets no turn in a round that overlaps the dates. The bot
  names those rounds when the schedule starts. After the lock, the host
  pauses the person's new offers instead. Queue mode has no away dates.
- **Expiry.** An expired offer goes back to the queue. The pair is not seen.
  The person stays ready, gets one DM, and moves down the fill-in list. The
  host is told. There is no cooldown, no strike, and no automatic pause.
- **Re-offer after an expiry.** The app offers the same track to the same
  person again only as a last resort. That is when no other eligible person
  can take it. A host appointment can use the pair at once.
- **Group swaps.** Groups swap every K rounds, where K keeps 3 to 5 phases.
  Group membership is hidden from participants.
- **Skips at the reveal.** The reveal shows skipped turns as an anonymous
  count. It never names the person who skipped.
- **Owners and titles.** They stay hidden until the reveal. The open schedule
  shows only the assignments.
- **Starter pack.** An event has a pack or no pack. When the host adds a pack,
  the event is a pack event. Without a pack file, there is no pack. A module file, or a zip
  with one module format, sets the track format (D-087). The app posts the
  pack in the announcement channel when joining opens, and sends it to each
  person who joins. A person who joins by sending a file gets it once (D-125).
  The app compares the
  samples of each Round 1 track with the pack. When they differ, the host gets
  a review card: Keep it or Ask for a new file. The app never refuses a file
  by itself (D-120). A paused signup still accepts a held late seed (D-126).
  After Round 1 closes, the Ask for a new file action is blocked with the
  reason; the host reopens Round 1 first (D-125).
- **File formats.** Without a module template, each track keeps the format of
  its seed. The default set is `.it`, `.mptm`, `.xm`, `.mod`, `.s3m`, `.mtm`,
  `.669`, `.wav`, `.flac`, and `.mp3`. The largest file is 20 MiB.
- **File links.** A participant can send a direct https link in a DM instead
  of an attachment. The bot downloads the file with the same limit and the
  same checks. It never stores or forwards the link (D-120). The bot reads a
  link only when the DM text is the link alone. It reads a link only from a
  participant with an open turn, or while Round 1 is open (D-121). The host
  computer downloads the file, so the server of the link sees the IP address
  of the host computer (D-121).
- **Thread files.** In the private-thread fallback, the participant mentions
  the bot in the same message as the file. The bot has no Message Content
  intent, so Discord shows the bot a thread file only in such a message
  (D-121).
- **Claim first.** The bot sends the file only after the person claims
  (D-004). An unclaimed offer is not seen. A claim, a submission, and a
  claim-then-skip are seen.
- **Notes.** A participant can add one optional note to each submitted turn,
  at most 300 characters. The note shows at the reveal next to that edit. The
  person can change or clear it until the reveal. Comments are always
  optional.
- **Titles.** The last editor names the track. The final editor can change
  the title until the reveal, and the audit log records each change. A queue
  opens titles when the queue stops or finishes (D-125).
- **Reveal.** The host triggers the reveal. The layout is fixed. The album
  order is secret-shuffled. A large export goes through a link that the host
  shares.
- **Replans.** There are no replans after the schedule locks.
- **Host play.** The host can also play. The rules state that the host can see
  the mapping.
- **Files.** Event files stay until the host deletes the event. Backups keep
  their own retention.
