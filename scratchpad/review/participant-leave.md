# Participant review — leaving mid-event

**Persona:** participant who wants out. Life got busy. Holds a track right now.
**Surfaces read:** `crates/swap-engine/src/leave.rs`, `inbound.rs` (leave prompt,
confirm, left gates), `engine.rs` (skip, fill-in, reveal DMs), `preferences.rs`
(track card), `delivery.rs` (`Left`), `restore_recovery.rs` (`LEFT_TEXT`),
`specs/features/join_and_seed.feature` (@leave).

## Answers to the four questions

| Question | Verdict |
|---|---|
| Is leaving one decision? | Yes. One `Leave` control → one warning → one `Confirm`. |
| Does it say what happens to the held track? | Partly. "moves on unchanged" hides that your unsent work is gone. |
| Does it say what happens to credits? | Claims "stay", but you get no reveal DM, so you never see them. |
| Can you come back? | Only if the host thinks of it. No way for you to ask. |
| Anything that makes you feel trapped? | Yes — the exit is real, but the door back is not yours to open, and every later attempt is a dead end. |

## Must-fix

1. **No way back, and every path is a dead end.** `leave_event` is final for
   you (`inbound.rs` 1032, 1245; `engine.rs` 1328). Rejoin, a new seed, any
   command all answer "You left this swap." with no next step. The warning's
   "Only the host can ask you back" is honest but useless: nothing lets you
   tell the host you are free again. Fix: the left reply and the leave DM name
   the next step ("Ask the host in #… if you want back in"), and/or a
   `Ask to rejoin` button that raises one host alert. Without it the product
   punishes the exact person it is aimed at: the one whose week got busy.
2. **The consequences of the held track are understated.** `LEAVE_WARNING`
   says a held track "moves on unchanged". From the participant's side that
   reads as "the track is fine", not "the edit in your DAW is abandoned and the
   next person restarts from the last sent version". Add: "Work you have not
   sent is lost." (D-051 skip → `skip_in`, status `SkippedAfterClaim`, track to
   `AwaitingHandoff`, fill-in starts — all correct in code, invisible in copy.)
3. **"Your seed and credits stay" is true for the album and false for you.**
   `engine.rs` 6497–6504 sends no reveal DM to a leaver, and the leave DM says
   "The bot won't message you again" (`restore_recovery.rs` 37). So the credit
   stays and you never learn it exists. Say it plainly: "Your name stays on the
   album credits in the channel. You will not get the reveal message."

## Should-fix

4. **The warning contradicts itself.** "The bot stops messaging you" plus
   "Only the host can ask you back" — but the restore invitation *is* a bot DM
   (`PendingDelivery::Restore`). Either promise the one possible message or
   drop the absolute.
5. **`Leave` sits in the middle of the everyday row.** `track_card_buttons`
   puts it third of five (Extend, Pause, **Leave**, Title, Step in) and on the
   closed card between Title and Step in, in Secondary style. An irreversible
   action should not be adjacent on both sides to the two buttons people press
   most. Confirm saves the misclick; it does not save the 40 words of bad news.
6. **One dense sentence-paragraph, no hierarchy.** Five consequences in one
   block; the two that cost the person something (lost unsent work, no return
   on your own) are in the middle. Break into lines, lead with what you lose.
7. **No Cancel on the warning.** The only way out of the warning is to ignore
   it. A `Keep my place` button costs nothing and removes the feeling of
   standing on a trapdoor.
8. **Confirm dies at 15 minutes.** `LEAVE_CONFIRM_SECS` is an interaction-token
   limit applied to a persistent component. Copy is honest ("within 15
   minutes"), but a person who reads, thinks, and comes back gets "Nothing
   changed. Press Leave … to start again." Acceptable friction, no fix needed —
   record it as deliberate.
9. **A leave in schedule review is invisible to you.** It voids nothing at the
   time (`leave.rs` has no plan void, unlike `answer_restore`); the host only
   learns when start is blocked. Fine for the host, but tell the leaver nothing
   and they think they left cleanly.

## What works, keep it

- Leaving needs no host approval. Nobody holds your exit hostage.
- The seed and past edits stay; no blame, no reason asked, no exit interview.
- Nothing is silently auto-advanced: the stranded slot goes to fill-in and the
  host is alerted, not the leaver punished.
- Offer-only leave is not seen (`skip_in` → `SkippedBeforeClaim`), so a leave
  costs you no pair you never touched.
- Leaving is blocked after reveal, which is right, and the prompt says "not in
  an open swap event" instead of leaking why.

## Fix order

3 (credits truth) → 2 (unsent work) → 1 (a way to ask back) → 4 (self-
contradiction) → 5 (button row) → 6/7 (warning layout, Cancel) → 9 (tell the
leaver about the schedule).

**Skipped:** host UI (Mark as left / restore dialogs), `mid_event.rs` copy,
the 15-minute window itself, docs/PRD.
**Not checked:** evidence that the reveal channel is open to a leaver who left
the server; the D-051 decision text.
**Risk:** fix 1 adds a new participant→host request channel that needs its own
Gherkin scenario, throttle, and audit entry; without it the persona's only
recovery is guessing that the host can act.
