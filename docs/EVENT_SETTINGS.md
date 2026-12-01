# Event settings

This file lists every event setting, its default, its options, and its lock
behaviour. The host can change a setting only when the lock column allows it.
All instants are UTC in the database and local in the UI. The async release
time is a wall-clock time in the host IANA zone (D-042). The event stores the
zone. The release keeps its local time across a daylight-saving change.

A row marked **decided, building in MSW-###** is an accepted decision that the
code does not implement yet. The named issue builds it. Range enforcement is a
target specification: the app rejects only a value at or below zero for the
time windows today.

## The roster lock and the setup form

The setup form changes every setting while the event is in Draft or Signup.
After the roster lock (`lock_roster`), the setup form changes only two settings:

- the round length, for the rounds that are not open yet (MSW-114);
- the quiet hours.

The form shows every other setting as read-only and names the lock. The engine
refuses a change with one sentence that names when the setting locked (MSW-202).
The app never accepts a change that breaks stored data. The rounds cannot go
below the planned rounds or the opened rounds. The mode cannot change when seeds
exist. The pack type cannot change when files are stored.

A new round length must hold the phase chain of a round (MSW-114). In classic
mode the shortest round is the claim window, because the claim deadline is the
round deadline. In async mode the shortest round is one hour to edit. The
longest round is 336 hours. The app refuses a length outside the bound and
names the bound. The change applies to the next round and to every later round
that has not opened. Each affected deadline moves by the same delta. The plan
and the assignments do not change. The host picks one reason from a short list.
The app writes one audit entry and one announcement.

The `Lock at commit` column below states whether the event rules need the value
to stay fixed. MSW-202 makes the setup surface stricter: a row marked `No` is
still read-only in setup after the lock, because it has no separate change
action.

## 1. Event identity

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Event name | `Monsquaz Swap <n>` | Free text | No |
| Guild / server | The host's selected guild | One active event per guild | Yes |
| Host | The app owner | One primary host | Yes |
| Co-hosts | None | Add Discord accounts; full mapping access; audited. Decided, building in MSW-117 | No |
| Language | English | English in v1; strings are i18n-ready | No |

## 2. Mode, length, completeness

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Mode | Classic for 12 or fewer participants; async for more | Classic, Async | Yes |
| Classic length | `N` total rounds: R1 seed and R2..RN exchanges | Any number from 2 to `N` | Yes |
| Overcrowding warning | On above 12 participants | On, off | No |
| Seed deadline | 7 days | 1–30 days | Yes |
| Async completeness | Exposure: every participant receives every planned track | Exposure; capped rounds with coverage report; no completeness promise | Yes |
| Async length | `N-1` for 12 or fewer; 6–8 rounds above 12 | Host can choose full exposure; the planner shows the projected duration | Yes |
| Async handoff deadline | 24 hours after claim | 12–168 hours | Yes |
| Async expected songs | Seeded track count | 1–1000; must be reached before start | Yes |
| Async claims per participant | Tracks minus one | 1–40; must be below the track count | Yes |
| Async release | 18:00 in the host IANA zone, two waves two hours apart | Any HH:MM in the host IANA zone; the second wave is two hours after the first | Yes |
| Async late seeds | Off | Off; host review with a feasibility check. Built in MSW-159. The extra claim takes effect when the claim cap is enforced (MSW-153) | Yes |
| Classic round deadline | 24 hours; final exchange 48 hours | 12–336 hours; final can differ | Yes |
| Classic reveal projection | Recomputed at every round open or deadline move | Host sees `Reveal about <weekday date>` as an estimate | No |
| Participation | Strict full exposure | Strict; Flexible earliest rounds with gaps | Yes |
| Schedule visibility | Own assignments only | Own assignments only; Open schedule (assignments only, D-045) | Yes |
| Away ranges | None | Host-recorded UTC ranges; planner skips overlapping rounds | No |
| Round/phase dates | Host-set | Calendar windows; host can shift | No |

Rules:

- Classic `N` total rounds means every participant can touch every other track:
  R1 seed and N-1 exchanges.
- The `rounds` settings key stores the exchange rounds only, `N-1`. The total
  is the exchange rounds plus the R1 seed round. The planner, the strict
  check, and the join buttons use the exchange rounds.
- Strict participation requires every active claim cap to cover every
  exchange round. The join buttons start at the exchange rounds. Flexible participation gives each person the earliest rounds
  up to the cap and leaves coverage gaps. The host fills the gaps.
- The host can raise one claim cap during schedule review, after the roster
  lock and before the event starts. The raise writes one audit entry with the
  host as the actor. The participant can change the cap only before the
  signups close.
- An away range removes the overlapping projected rounds. Strict participation
  refuses the plan and asks for flexible participation.
- A plan with any empty cell cannot lock. The planner names the round and the
  track of every empty cell. The host can fill the cells, or confirm them with
  one explicit override that records the empty cells in the audit log
  (MSW-217). The override is a secondary action, never the primary action.
- Open schedule shows which participant edits which track code in each round.
  It must never show seed owners, titles, or comments before the reveal
  (D-045). `/swap status` and the join card follow this rule.
- Above 12 participants, each track can have many contributors. The planner
  must show the contributor count and the event duration.
- The host can cap the length. A capped event does not touch every track with
  every participant.
- Async "exposure" means a participant claims a track at least once. The
  planned exposure set depends on the chosen length. Full N-1 exposure is the
  special case; capped events report coverage and gaps. Exposure does not mean
  the participant submits an edit. A claim-then-skip or a claimed deadline miss
  counts as seen. The app must report exposure gaps and must not loop forever.
- Full async exposure takes about 2–3 months at 40 participants. The planner
  must show this estimate before the host chooses it.

## 3. Classic groups

Async mode has no formal groups. It uses one global queue and the
social-diversity objective. Optional genre/mood content tags can come later.

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Group suggestion | Simulation lookup | Lookup, single group, manual | No |
| Group count | Lookup: 1 for ≤9; 2 for 10–13; 3 for 14–18 and 23–32; 4 for 19–22 and 33–40 | 1–4, or manual | Yes |
| Group size | Balanced, 5–12 | Soft bounds; warn outside | Yes |
| Group visibility | Hidden | Hidden, host-only names | Yes |
| Rotation default | Participants | Participants; track pools; merge/re-split. The app refuses rotate both (D-012). Built in MSW-160 | Yes |
| Scheduler strategy | Balanced | Balanced, random matching, cyclic | No |
| Swap cadence | `K ≈ T/4` (3–5 phases) | K rounds, calendar, host-triggered, exhausted | No |
| Exhausted policy | Allowed with a warning | Warn when `group_size > T+1` | No |
| Calendar early swap | Auto-early by default | Auto-early, strict calendar | No |
| Merge/re-split | Repair only | Repair, scheduled, host-only, never | No |
| Unequal groups | Warn and suggest | Warn, hard equal, allow any, auto-rebalance | No |
| Infeasible phase | Global pool fallback | Fallback, shorten phase, stall, retire | No |

## 3a. Fill-in cover

These settings describe how the bot finds a person for a stranded classic
slot. The bot applies the flow and both windows. A host appointment uses the
later of the round deadline and the fill-in edit window.

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Fill-in flow | Host appoints | Host appoints; auto-chain with 3 offers; host orders a list | Yes |
| Fill-in claim window | 6 hours | 1–48 hours | Yes |
| Fill-in edit window | 24 hours from the claim | 1–336 hours | Yes |

Rules:

- The bot offers the slot to one person at a time.
- The host orders the people for one stranded slot. The list has no size
  limit (D-070). It is not an event setting.
- The claim window starts when the bot sends the offer. The edit window starts
  when the person claims (D-069).
- A seeded participant takes at most one extra fill-in turn in one round
  (D-063).

The scheduler setting is available through the event settings API. The event
wizard selector is a follow-up. `ScheduleOutcome.fallback` reports when a
strategy used random matching. The plan record and UI do not persist that flag
yet.

The group lookup runs when the planner generates the plan, because the active
roster is known then. The plan stores the effective group count and size. The
manual count and size controls are enabled only for the Manual group mode.
Soft-bound and cadence warnings do not block the plan. Participants rotate one
group forward at each phase. A group phase that cannot fill uses the global pool
for that phase and reports a host warning. Groups return in the next phase.
Before the event starts, the host can repair an underfilled or unequal draft.
The repair writes a new plan version with the reason `group repair` and an audit
entry. Active-phase replans are not in v1.

Rules:

- The planner must show the fun estimate and the guardrails. The fun score is
  host-only.
- The planner must explain an infeasible phase with the exact people and
  tracks.
- Group membership is hidden from participants.
- A group swap must not break the seen ledger.
- Async mode has no groups and no group migration (D-024).

## 4. Visibility and anonymity

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Schedule visibility | Hidden | Hidden; visible assignments only | Yes |
| Visible-schedule surface | None | `/swap status` + pinned post | No |
| Owner visibility | Hidden | Hidden; host-only | Yes |
| Track title visibility | Hidden | Hidden until reveal; visible | Yes |
| Group membership | Hidden | Hidden; visible to members; full | Yes |
| Public progress | Status + countdown | Status + countdown; exact counts; coarse buckets; nothing | No |
| Status post | On | On; off. One message in the announcement channel, edited in place. It shows the phase, the counts, and the next deadline. It never names a person, a track, or a title. Needs Manage Messages to pin | No |
| Exact counts after deadline | Allowed | Allowed, suppressed | No |
| Participant progress | Personal season view | Personal season; current offer only; global dashboard | No |
| Skip visibility at reveal | Anonymous aggregate | Host-only; anonymous aggregate; public named | Yes |
| Comments/questionnaire visibility | Host + reveal | Host + reveal; host only; public at reveal | Yes |
| Host participation | Allowed with disclosure | Allowed, no, co-host plays | Yes |
| Stream-safe mode | On when the presenter opens | On, off | No |

Rules:

- If the schedule is visible, participants see past and future assignments.
  They do not see owners or titles.
- Public progress must not allow a participant to identify who is late. Use
  status and countdown before the deadline.
- The status post shows only aggregate facts. It edits one message in the
  announcement channel and coalesces edits to respect the Discord rate limit.
- The host can see the mapping. The rules must say this.
- The app does not enforce a minimum participant count and does not show a
  small-event anonymity warning. The rules state the limits; the host decides.

## 5. Starter pack and samples

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Pack type | Module template + samples | Module template + samples; samples only; reference track; none. With none, Round 1 opens without a pack. A reference track sets the style; participants must not use its audio. Built in MSW-161 | Yes |
| Pack requirement | Required with warnings | Required with warnings; recommended; no enforcement | Yes |
| Pack check | Hash report + host review | Hash report; name report; manual | No |
| New samples | Disallowed | Disallowed; host-approved; allowed | Yes |
| Altered pack samples | Allowed | Allowed; disallowed | Yes |
| Added instruments | Allowed | Allowed; disallowed | Yes |
| Pack delivery | DM at join/start | DM; pinned post; both | No |

Rules:

- The pack check must not reject a seed for a suspected new sample. It must
  flag the seed for host review.
- The host decides whether to accept a flagged seed.
- The app must store the pack hash and the seed report.

## 6. Files and formats

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Track format | From the module template in the starter pack. Without one, each track keeps the format of its seed | Derived from the starter pack (D-087). No host setting. The default set is `.it`, `.mptm`, `.xm`, `.mod`, `.s3m`, `.mtm`, `.669`, `.wav`, `.flac`, `.mp3` | Yes |
| Format change | Forbidden | Forbidden; allowed with warning | Yes |
| Maximum file size | 20 MiB | 1–20 MiB | Yes |
| Oversized fallback | Bot downloads link; else host import | Bot download; host import; reject | No |
| Metadata scrub | Module-aware | Module-aware; filename-only; off | Yes |
| Corrupt file | Reject + allow replace | Reject; quarantine; accept | No |
| Resubmission | Latest wins, keep all | Latest wins; one submission; host approval | No |

Rules:

- The bot must download an attachment before the Discord CDN URL expires.
- The app must never use the participant filename as a storage path.
- The bot must remove the original holder and version from the outbound name.
- The app must keep an untouched original in a host-only vault.
- The app must remove the tags from a WAV, FLAC, or MP3 file before delivery.
  The audio data must not change.
- The app must refuse an Ogg file. The scrub cannot remove Ogg tags safely.
- The app must refuse a zip file as a seed or an edit. A zip is only for the
  starter pack.
- The module template in the starter pack must set the track format for every
  seed and edit. The host must not set a file-type list. An event without a
  module template must take the default set.
- The app must keep the saved file formats of an event from before D-087. The
  app must not lose them when the host saves setup.

## 7. Delivery and claim

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Claim first | On | On (fixed; D-004) | Yes |
| Claim window | 24 hours | 1–48 hours | Yes |
| Claim reminder | 12 hours after offer (async only) | 6h; 12h; none; custom. The reminder must be before the end of the claim window. A classic event keeps no reminder | No |
| Ready gate | On | On; off | Yes |
| Expiry protection | Host review: the expiry opens a host decision. The app pauses no one by itself | Host review; strike + cooldown (the app starts a cooldown at the first expiry and pauses at the second, with no host decision); cooldown only; none | No |
| Same-track re-offer after expiry | Never | Never; after cooldown; last resort; host | No |
| Release windows | Two waves, two hours apart | Two waves (fixed; D-025) | No |
| Release time | 18:00 in the host IANA zone | Any HH:MM in the host IANA zone; changeable | No |
| Release change | Unclaimed offers shift; claimed assignments keep their due date | Unclaimed shift, claimed keep (fixed; D-025). The host sets the time at creation; a change to an active event is not built | No |
| DM fallback | Private thread | Private thread; host mediation; block join | Yes |
| Submission channel | DM attachment | DM; slash command | Yes |
| Receipt | On | On; off | No |

Rules:

- The bot sends the file only after the participant claims.
- A claim starts the async deadline.
- An unclaimed offer does not mark the pair seen.
- A claim-then-skip marks the pair seen.
- The claim reminder is one DM for each offer. A claim cancels it. The text
  states the remaining time and a Discord timestamp.
- The app refuses a claim reminder at or after the end of the claim window.
- The expiry presets (D-041):
  - **Strike + cooldown**: the first expiry starts a 24-hour cooldown. The
    second expiry pauses the participant and alerts the host. This is the only
    preset that pauses without a host decision.
  - **Cooldown only**: every expiry starts a 24-hour cooldown. The app does not
    pause the participant.
  - **Host review** (default): the expiry opens a host decision. The app sets
    no automatic cooldown or pause.
  - **None**: the expiry has no automatic effect.
- An expired offer never marks the pair seen.
- A resume clears the participant's expiry strikes and cooldown.
- The app does not offer a track to a participant in an active cooldown. The
  queue reports the cooldown as the reason.
- Re-offer after expiry (D-041):
  - **Never** (default): the app never offers the expired pair again.
  - **After cooldown**: the app can offer the pair after the 24-hour pair
    cooldown.
  - **Last resort**: the app can offer the pair only when no other eligible
    person can take the track.
  - **Host decides**: the expiry opens a host decision. The host can re-offer
    the pair.
- The classic fill-in path applies the same expired-pair rule. The host list and
  the automatic chain cannot bypass it.
- The release time is a wall-clock time in the stored host IANA zone. A time in
  a spring-forward gap moves forward by the gap width. An ambiguous time uses
  the earlier offset. Two waves run two hours apart.

### Fill-ins (classic)

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| `fill_in_flow` | `host_appoints` | `host_appoints`; `auto_chain`; `host_list` | No |
| `fill_in_window` | 24 hours | 1 hour to 14 days | No |
| `fill_in_claim_window` | 6 hours | 1 to 48 hours | No |
| Fill-in due time | Later of the round deadline and now plus `fill_in_window` | The host can set a future UTC time for each appointment, at most 14 days away | No |

Rules:

- A slot needs a fill-in after a pre-claim skip or a skip after a claim. It
  also needs one after an unclaimed offer at the deadline, or after a turn
  that the host marks missed.
- Tier 1 is a dedicated fill-in: a volunteer, or a signup without a seed at
  roster lock. The claim cap applies to a dedicated fill-in.
- Tier 2 is a seeded participant who submitted their own turn in the current
  round. The current plan must not give that participant the track in any
  round.
- The app offers tier 2 only when no tier-1 person is eligible.
- A tier-2 person can take at most one extra turn in one round. A pre-claim
  skip does not count as an extra turn (D-063).
- Both tiers need a ready, active person who has no active assignment, does
  not own the track, and never saw the track.
- A tier-2 turn is an extra turn. The extra turn does not count toward the
  claim cap of the participant. The reveal marks the turn as a fill-in.
- The app ranks the people in one tier by fewest edits, then by a stable
  hash of the event, the track, and the person.
- `host_appoints`: the host selects one eligible person. A skip or an expiry
  of that offer opens a host decision that lists the next eligible people.
- `auto_chain`: the bot offers the slot to one ranked eligible person at a
  time. The chain walks every eligible tier in rank order. Tier 1 comes first
  and tier 2 comes next (D-064). The first claim wins. After 3 offers, the bot
  stops and opens a host decision.
- `host_list`: the bot opens a host decision. The host orders any number of
  people in the order they choose. The bot offers the slot down the list in the
  same way (D-070). The tier rule still applies: the bot offers tier-1 people
  first, and the host order applies inside each tier.
- Each chain or host-list offer gets `fill_in_claim_window` to claim. A claim
  starts the edit window `fill_in_window` (D-069). A host appointment keeps
  the due time that the host sets, even when it is before the round deadline.
- The bot checks eligibility again before each offer. The bot never offers
  the slot to a person who is not eligible.
- The bot does not send a chain offer during the quiet hours of the person.
  The chain waits and continues after the quiet hours.
- A fill-in never moves a round. The next classic round cannot open while a
  fill-in offer or turn is active. When the host opens the next round, a
  waiting chain stops and the track passes unchanged.
- The bot refuses a fill-in for a cell that is not stranded. A submitted turn
  or an active holder blocks the appointment.

## 8. Deadlines, reminders, extensions

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Deadline type | Soft | Soft; hard with grace; hard auto-skip | Yes |
| Reminder ladder | 50%, 80%, 95%, deadline | Percentage; fixed offsets; daily; host-set. Quiet hours defer a step; the next awake tick sends the latest step once and names the cause. | No |
| Quiet hours | 22:00–08:00 local | Any window; off when start equals end; per-participant | No |
| At-deadline prompt | On | On; off | No |
| Extensions | +1h, +6h, +12h | Host-defined presets | No |
| First extension | Auto-approve up to 6h | Auto; host approval | No |
| Maximum extensions | 2 per assignment | 0–2 (D-010); the code uses 2 | No |
| No-response fallback | Grace, then host | Grace + host; auto-skip; wait | Yes |
| Host deadline prompt | DM + decision card; 6h target | 6h target; no target; host-set | No |
| Event pause | Host action | On. Decided, building in MSW-113 | No |

## 9. Fill-ins

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Fill-in due time | The later of the round deadline and now plus `fill_in_window` | Host-set due time, at most 14 days away | No |
| Fill-in flow | `host_appoints` | `host_appoints`; `auto_chain`; `host_list` (D-064, D-070) | No |
| Fill-in offer claim window | 6 hours | 1–48 hours. The edit due time starts at claim (D-069) | No |

A seeded participant can take at most one extra tier-2 fill-in turn in one
round. There is no event-wide cap (D-063).

## 10. Join, leave, rejoin

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Join mode | Self-serve + join by submission | Self-serve; role-gated; manual | Yes |
| Join by submission after R1 | Held for host approval | Held until the host closes Round 1; refuse | No |
| Late seed cutoff | Seed deadline | Seed deadline; host close | No |
| Late seed integration | Host choice; if allowed in a capped event, extra quota + minimum editor quota | Extra quota + minimum; no late seeds; fill-in only | Yes |
| Unseeded signup | Auto fill-in | Fill-in; waitlist; remove; spectator (not in v1) | Yes |
| Leave | Allowed after one confirm; immediate (D-051) | Allowed after one confirm; before lock only; host approval | Yes |
| Rejoin | Host restore with the person's consent, from the next round (D-051) | Host restore with consent; rejoin with replan (MSW-128); next event; host. The invitation expires after 7 days (D-068). | Yes |
| Participant cap | None | None; cap; waitlist | No |

## 11. Comments, naming, reveal

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Comments | Note + questionnaire | Note + questionnaire; note only; questionnaire only; none | Yes |
| Comment visibility | Host + reveal | Host + reveal; host only; next holder (not v1) | Yes |
| Comment requirement | Optional | Optional; host can require questions | No |
| Final naming | Last holder at final submission | Last holder; previous submitter; host; code | Yes |
| Titles at reveal | Final only | Final; final + original; original; host | Yes |
| Reveal trigger | Host after release stream | Host after stream; scheduled; simultaneous | No |
| Reveal audience | Whole server | Whole server; participants; role | No |
| Reveal layout | Host-configurable | Per-track + pinned album; album + threads; single post | No |
| Comments at reveal | All, attributed | All attributed; all anonymous; host selects; private | No |
| Skips at reveal | Anonymous gaps | Anonymous gaps; named; hidden; host | No |
| Fun stats | On | On; minimal; off | No |
| Runbook export | Markdown + HTML | Markdown + HTML; PDF; JSON; none | No |
| Personal keepsake | On | On; final album only; host | No |
| Large export delivery | Host chooses; default host-mediated link | Host-mediated link; split DMs; Discord parts | No |
| Album order | Secret-shuffled | Secret-shuffled; host curated; submission order | No |

## 12. Commit-reveal, audit, privacy

| Setting | Default | Options | Lock at commit |
|---|---|---|---|
| Commit-reveal | On | On; audit only; off | Yes |
| Replans | Not in v1 | No cap when built (D-043); each replan creates a new commitment and an audit entry. Decided, building in MSW-128 | Yes |
| Verification file | `verify.txt` in the reveal | Participants check the seal with `sha256sum` and `/swap verify` (D-043). Built in MSW-158 | Yes |
| Audit log | On | On | Yes |
| Mapping access | Host only until co-hosts exist (MSW-117) | Host; co-hosts; per-person | No |
| Data location | User-chosen library | Library; app data. The app uses the app data folder today; the library choice is not built (D-005) | No |
| Backups | Auto + restore wizard | Auto; manual; off. Decided, building in MSW-115 | No |
| Retention | Until host deletes/archives | Per-event; fixed period | No |
| Telemetry | Off | Off; opt-in diagnostics | No |
| Update | Off | Off; later | No |

## 13. Lock matrix

At schedule commit, these settings lock:

- mode, length, completeness target;
- group count, group sizes, rotation default, group visibility;
- schedule visibility, owner/title visibility, skip visibility;
- pack type, pack requirement, new-sample policy;
- allowlist, format-change policy, metadata scrub;
- claim-first, claim window, Ready gate, DM fallback, submission channel;
- deadline type, no-response fallback;
- fill-in due time, fill-in flow, fill-in offer claim window;
- join mode, late-seed policy, unseeded-signup policy, leave/rejoin policy;
- comments visibility and requirement, final naming, commit-reveal.

These settings stay changeable with an audit entry:

- release time and future offers;
- expiry protection and same-track re-offer;
- claim reminder;
- reminders and quiet hours;
- extensions;
- co-hosts;
- public progress detail;
- reveal layout and audience;
- backups, retention, diagnostics.

## 14. Presets

| Preset | Mode | Length | Groups | Deadline | Release | Notes |
|---|---|---|---|---|---|---|
| Classic Monsquaz | Classic | N (R1 + N-1) | 1 for ≤9; lookup above | 24h; final 48h | One/day | Hidden schedule, full anonymity |
| Fast Async | Async | N-1 handoffs | None (async has no groups) | 24h from claim | One/day | Per-person queue, claim-first |
| Large Group Swap | Classic | N (R1 + N-1) | Lookup, K≈T/4 | 24h; final 48h | One/day | Participants rotate; cross-pollination |
| Casual | Classic | 8 total | 1–2 | 48h | One/day | Shorter, relaxed |
| Custom | — | — | — | — | — | No preset |

The host can save a custom preset. The wizard must show a reset-to-recommended
action for each section.

## 15. Open settings questions

| # | Question | Default | Trigger |
|---|---|---|---|
| 1 | Exact retention period | Until host deletes; backups 90 days; logs 30 days | Before public release |
| 2 | Windows SmartScreen copy | Document + checksum | Before beta |
| 3 | Pack delivery channel | DM + pinned post | Before pack implementation |
| 4 | Async content tags | Optional later; no participant groups | After v1 |
| 5 | Expiry strike defaults | Closed by D-041: strikes reset on resume. The default preset is host review (MSW-283) | Closed |
