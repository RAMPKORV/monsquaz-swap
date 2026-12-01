# Review wave — participant who missed an offer

Persona: participant, asleep when the offer DM arrived, opens Discord the next day.
Read: `crates/swap-engine/src/engine.rs` (expiry + cooldown),
`delivery.rs` (expiry timing / DM plumbing), `preferences.rs`
(`/swap status` buttons, pause/resume buttons), `inbound.rs` (commands,
copy, status text), plus `repos.rs`, `counts.rs`, `status_post.rs`,
`settings.rs` for the defaults that decide how it feels.

Verdict: I understand *that* it expired. I do not understand *why it matters*,
I cannot see *when the next offer comes*, and the only way back is a command
that no surface names. Nothing shames me in public.

---

## What is already right (do not regress)

- **A missed offer costs me no track.** `expire_offer` (engine.rs:6263-6316)
  records no seen row; only `skip_in` records seen, and only after a claim
  (engine.rs:6228, 6242-6252). Invariant 1 holds. My turn quota is untouched.
- **First-time copy is blameless.** `expired_offer_text` (engine.rs:6151-6155):
  "Your offer for track {code} expired. Nothing to do. Your next offer arrives
  here." Confirmed by the test at delivery.rs:2222-2229.
- **Reminder arrives before expiry.** `ClaimReminder` (engine.rs:9708-9711)
  names the track and the claim deadline in `:f`, 12 h by default
  (settings.rs:203) before a 24 h window (settings.rs:178).
- **Public surface never names me.** The status post shows aggregate
  `Ready {n}` (status_post.rs:271) and "Names stay hidden until the reveal".
  A strike silently drops the Ready number; no public wall of shame.
- **Classic mode has no cooldown to recover from.** `apply_expiry_policy`
  returns after recording the pair (engine.rs:8383-8386).

## Findings

### M1 — `/swap status` cannot tell me I was struck, cooled down, or paused. Must-fix.

`ParticipantScheduleView` (engine.rs:10087-10095) has no readiness, cooldown,
strike, or pause field, and `status_text` (inbound.rs:3928-3973) prints an
expired turn as nothing (`_ => continue`, inbound.rs:3952). So the day after a
miss, `/swap status` answers "You have edited 0 tracks." with one button,
"Change timezone". I open the exact screen for "what is going on" and learn
nothing. Since `/swap status` is the only place a participant is meant to look,
this is the failure that makes the rest of the findings expensive.
Fix: add readiness and `cooldown_until` to the view and one line to
`status_text`, e.g. "Paused. /swap resume when you are ready." or "Next offer
after <t:{until}:R>."

### M2 — The auto-pause DM tells me the host must resume me, and that is false. Must-fix.

engine.rs:8439: "A second offer expired. The queue paused your offers until the
host resumes you." But `/swap resume` (inbound.rs:3437-3459) calls
`set_participant_ready(.., true, ..)`, which calls `ExpiryStateRepo::reset`
(engine.rs:3762-3763) and **deletes** the strike/cooldown row
(repos.rs:4285-4292, `DELETE FROM participant_expiry_state`). The host alert for
the same event says "until a resume or a host action" (engine.rs:8449), so the
engine knows the participant path exists. The DM that reaches me denies it.
This is the single line that decides whether I wait for a human or recover
myself, and it points the wrong way. Fix: "Your offers are paused. Press
Resume on your track card, or type /swap resume." Keep the host alert.

### M3 — No Resume button exists unless I already hold a track. Must-fix (with M2).

`Action::Resume` appears in exactly one place, `track_card_buttons`
(preferences.rs:441-445), and that card is built from an assignment I hold. A
paused or cooling participant holds nothing, so there is no card, no button, and
no reply affordance — only a command nobody told me. `/swap status` buttons are
`Change timezone` and the pre-signup limit (preferences.rs:356-378).
Fix: when readiness is paused, `status_buttons` returns a Resume button.

### M4 — `/swap resume` silently buys back the 24 h cooldown. Must-fix (design call).

`EXPIRY_COOLDOWN_SECS` is 24 h (engine.rs:8349) and the default claim window is
also 24 h (settings.rs:178). The cooldown really blocks offers: readiness pass
skips on `cooldown_until` (engine.rs:4249-4263) and late-seed feasibility counts
only non-cooling people (engine.rs:1819-1822). So a miss can cost a whole claim
window — and one `/swap resume` erases it, with no audit line on the participant
side beyond `expiryStrikesReset` (engine.rs:3771). Two participants with the
same miss get different outcomes depending on whether they guessed the command.
Decide one: either the cooldown is real and resume must not clear it, or it is
advisory and the copy must say so. Do not leave it as a discoverability lottery.

### M5 — In `HostReview` / `HostDecides`, the DM promises a next offer that will not come. Must-fix.

engine.rs:8481-8533 sends `expired_offer_text` when
`host_review || reoffer_after_expiry == HostDecides`. That text says "Nothing to
do. Your next offer arrives here." In those modes the re-offer waits on a host
decision (`HostDecisionRepo::insert(.. "expiry")`, engine.rs:8484-8500) and the
base option set excludes the pair. The copy contradicts the mode setting, and it
contradicts "no silent auto-advance" from my side: I am told the machine will
move, when in fact a person holds it. Fix: a fourth branch — "Your offer
expired. The host decides the next step; you will hear here."

### M6 — Escalation to pause is never announced before it happens. Should-fix.

The move from cooldown to pause is `strikes >= EXPIRY_STRIKES_BEFORE_PAUSE`
(engine.rs:8351, 8404-8411) and lives only in host settings
(settings.rs:734, `strike_cooldown`). No participant-facing string mentions that
a second miss pauses me. A person who read the first DM ("Nothing to do") has no
reason to think the second is different. Fix: append "One more missed offer
pauses your offers." to the cooldown DM.

### M7 — The expired offer DM keeps live buttons and stays forever. Should-fix.

Nothing edits or disables the original offer message on expiry; the dedupe key
work in delivery.rs:792-806 binds buttons to the offer id so a late press is
safe, which is correct, but the message still *looks* claimable a day later.
Late presses answer "The offer expired." (inbound.rs:3977) and, for a file,
"The offer expired. Wait for the next offer." (inbound.rs:3915). In the cooldown
or paused case that second sentence is wrong again: waiting is exactly what will
not work. Fix: edit the offer DM on expiry to the receipt text, and drop "Wait
for the next offer" for "This offer ended; check /swap status."

### M8 — Two time formats for the same question. Should-fix.

The claim reminder uses absolute `<t:{deadline}:f>` (engine.rs:9709); the
cooldown DM uses relative `<t:{until}:R>` (engine.rs:8476). "When is my next
offer" is a "from now" question. Use `:R` wherever the answer is a wait, and
keep `:f` for hard deadlines.

### M9 — The expiry DM front-loads a track code I can no longer use. Nice-to-have.

"Your offer for track S7F3A expired" (engine.rs:6151). The code is safe to show
(the offer named it), but after expiry it is noise in the one message that must
say what happens next. Lead with the consequence, keep the code second or drop
it in the cooldown/pause branches.

### M10 — Recovery path is undocumented in help. Should-fix.

`HELP_TEXT` (inbound.rs:3023) names Claim, Skip, the file drop, the card, and
Pause — not `/swap status`, `/swap pause`, or `/swap resume`, which are the three
commands that answer "I missed it, now what". A participant who runs `/swap help`
after a miss gets a list that does not include the fix.

## Answers to the brief

- **Do I understand what happened?** Partly. "Your offer expired" is plain, and
  the cooldown branch gives a time. I do not learn that I was struck, that the
  strike delays my next offer 24 h, or that a second one pauses me.
- **Is there a way back?** Yes, mechanically (`/swap resume`, engine.rs:3762).
  In practice: no, because the only DM that mentions a way back names the host,
  and no screen or help text names the command.
- **Does anything shame or punish me?** No shaming: no names on the roster or
  status post, no "late" label on me. Punishment: yes, 24 h with no new offer,
  equal to a full default claim window, and a second miss removes me from the
  queue; both are undisclosed at the moment they apply.
- **Can I recover without the host?** Yes by code, no by design. M1-M4 are the
  same bug seen from four angles: a self-service path that exists in the engine
  and is invisible to the person it exists for.
