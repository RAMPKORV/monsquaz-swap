# Participant surface — screen reader review (Discord)

Reviewer stance: participant who uses NVDA/JAWS/VoiceOver and never sees the
message. In Discord a button is announced as "<label>, button" and a select as
"combo box" whose only accessible name is its placeholder. Discord has no
`aria-label`, no button description, and no label on a select. Therefore the
label or the placeholder must carry the whole meaning. The message text above
the row is announced first, but a button-list user (`b` / rotor) hears labels
alone, so every label must stand alone.

Scope read: `crates/swap-discord/src/{port,http,inbound,command}.rs`,
`crates/swap-engine/src/{delivery,inbound,preferences,effects,cohost,copy}.rs`.
The mode builders are in `swap-engine`, not only `swap-discord`; both were read.

## Must-fix (the person is blocked or misled)

### M1. Claim-cap select options are bare numbers
`preferences.rs:195-205` builds options `label: "3"`, `value: "3"`.
Announced: "Pick from 3 to 20 tracks, combo box — 3, option; 4, option…".
A screen reader user cannot tell 3 tracks from 3 hours, 3 tracks from 3 rights,
or what the number changes. The placeholder is the only accessible name and it
disappears once a value is chosen, so the control becomes "3, combo box".
Fix: label each option `3 tracks`, value unchanged. Also set the placeholder
to the same noun (`Pick your track limit, 3 to 20`).

### M2. The timezone zone step has no Skip and no Back
`preferences.rs:293-313` gives the region step four regions plus Skip.
`preferences.rs:316-333` gives the zone step only city buttons; the flow
(`inbound.rs:1690-1712`) edits the same message in place, so nothing returns to
the region list. A person who picks "Asia/Pacific" and then wants "Skip" (or
picked Africa by mistake) is trapped in a list of up to 22 city buttons. A
sighted user recovers by picking a city and redoing it from `/swap status`; a
screen reader user must tab 22 buttons, change the zone, then start over.
Fix: add "Skip" and "Back" to the zone step (Skip already exists for the whole
picker, `ZoneChoice::Skip`).

### M3. "Title" says nothing out of context, and the same action has three names
- `preferences.rs:476` track card: `"Title"`.
- `preferences.rs:493-507` closed card: `"Title"`.
- `preferences.rs:527-530` prompt: `"Name the track"` / `"Name track {code}"`.
`HELP_TEXT` (`inbound.rs:3023`) tells the person "The card has Extend, Pause,
Leave, Title, and Step in." A button-list user hears "Title, button" and cannot
guess that it opens a rename modal. Fix: use "Name the track" in both cards and
in `HELP_TEXT`; use "Name track {code}" only where several tracks wait.

### M4. "Confirm" / "Decline" / "Cancel" name no object, and the negative verb changes
- Restore DM (`delivery.rs:822-837`): "Confirm", "Decline". The DM text
  (`delivery.rs:175`) explains both, but the buttons alone are unusable.
- Extend ask (`inbound.rs:1873-1886`): "Confirm", "Cancel" — same yes, a
  different no. A screen reader user who learned "Decline" meets "Cancel".
Fix: "Confirm: return to the event" / "Decline: stay out";
"Confirm: ask for 6 more hours" / "Cancel". Keep the words short enough to fit.

### M5. Same action, two labels: "Leave event" and "Leave"
`delivery.rs:565-575` writes "Leave event"; `preferences.rs:466-471` and
`preferences.rs:510-515` write "Leave". Copy tells the person to "Press Leave on
your track card" (`inbound.rs:2518`) and "Press Resume on your track card"
(`inbound.rs:1960`), so the short name is the one they are taught. `Leave` is
also the `Action::Leave` used everywhere. Fix: "Leave event" in all three
places and in `HELP_TEXT` and the two recovery sentences; update
`effects.rs:339` and `delivery.rs:2236` expectations.

## Should-fix (usable but costly)

### S1. One setting, three names
"Change limit" (`preferences.rs:169`) opens a modal titled "Set your claim cap"
(`preferences.rs:254`) with a field "Tracks to edit (1 to 20)"
(`preferences.rs:256`); the refusal says "claim cap" (`inbound.rs:3036`) and the
join text says "up to N tracks" (`delivery.rs:585`). A screen reader user must
map three nouns to one number with no visual cue. Pick one: "track limit".

### S2. "Claim" and "Skip" carry no object, and Skip is destructive
`delivery.rs:805-819`. "Skip" burns the turn permanently
(`delivery.rs:621-629`, `OFFER_EXPLANATION` `delivery.rs:609`) and is the
Secondary button next to the Primary "Claim"; the cost is one tap away behind
"What happens?". In the timezone step "Skip" means something harmless. Fix:
"Claim this track" / "Skip this track" (and keep the cost in the offer text),
or at least "Skip the offer" / "Claim the offer".

### S3. Numeric buttons in the narrow-range picker
`preferences.rs:234-244` renders the limit picker as buttons "1".."N" when the
range is under five. Announced "3, button" with no unit — the same defect as
M1, and the control type for the same task flips between buttons and a select
depending on the event's round count (`preferences.rs:178-180`). Fix: "3 tracks"
as the label, value unchanged.

### S4. "Step in" opens an explanation, not the action
`preferences.rs:479-485`. The slash command description is "How stepping in
works." (`gateway.rs:1152`) and `STEP_IN_TEXT` (`inbound.rs:3025`) explains it;
the button says "Step in", which promises to queue the person. Fix: "How
stepping in works".

### S5. The co-host invite buttons are "Accept" / "Decline"
`cohost.rs:203-216`. `invite_text` (`cohost.rs:185-190`) explains the role, so
it passes in context; a button-list user hears two bare verbs. Fix: "Accept
co-host" / "Decline co-host".

### S6. The zone list is 22 buttons in a row grid
`preferences.rs:316-333`. A screen reader user must tab every city. Discord
allows 25 options in a select and the zones per region never exceed 25
(`preferences.rs:669-673`), so a select with `Europe/London` labels is one
control instead of 22 tabs.

### S7. "Other number…" uses U+2026
`preferences.rs:214`. Some readers announce "ellipsis" or pause. Use three
periods or none: "Other number".

## Passes

- No emoji anywhere in participant labels or content (grep for the emoji
  ranges over `swap-engine/src` returns nothing; `http.rs:717,753` sends
  `emoji: None`). Nothing depends on an emoji as the only meaning.
- No colour-only meaning. `ButtonStyle` (`port.rs:13-17`) is Primary,
  Secondary, Danger; Danger is used once, on "Confirm: leave the event"
  (`inbound.rs:2497-2501`), whose label states the act. Colour adds emphasis,
  never information.
- No position-only meaning. The event picker for `/swap verify` labels buttons
  by event name (`inbound.rs:2352-2360`); host cards prefix options with a
  number and the option text (`cohost_card.rs:226-235, 557-563`).
- Answers to a press are self-contained sentences, not "Done." with a colour
  change; Discord does not auto-announce a new ephemeral message, so this
  matters. `ACK_TEXT`, `SIGNUPS_CLOSED`, `CHOICE_FAILED`, the timezone answers
  (`inbound.rs:1723-1735`), and the skip receipt (`delivery.rs:621-629`) all
  name the outcome.
- Every participant field has a label: modal title, field label, max length
  (`port.rs:61-70`, `preferences.rs:251-259, 547-556`). Discord supplies
  Submit/Cancel for the modal, and the field is a text input, announced with
  its label.
- Slash commands carry descriptions that Discord announces
  (`twilight.rs:684-695`, `gateway.rs:1139-1156`).

## Evidence index

| Finding | File:line |
|---|---|
| M1 | `crates/swap-engine/src/preferences.rs:195-205` |
| M2 | `crates/swap-engine/src/preferences.rs:293-333`, `crates/swap-engine/src/inbound.rs:1690-1712` |
| M3 | `crates/swap-engine/src/preferences.rs:476, 493-541`, `crates/swap-engine/src/inbound.rs:3023` |
| M4 | `crates/swap-engine/src/delivery.rs:822-837`, `crates/swap-engine/src/inbound.rs:1873-1886` |
| M5 | `crates/swap-engine/src/delivery.rs:565-575`, `crates/swap-engine/src/preferences.rs:466-471, 510-515` |
| S1 | `crates/swap-engine/src/preferences.rs:169, 254-256`, `crates/swap-engine/src/inbound.rs:3036` |
| S2 | `crates/swap-engine/src/delivery.rs:609, 621-629, 805-819` |
| S3 | `crates/swap-engine/src/preferences.rs:178-180, 234-244` |
| S4 | `crates/swap-engine/src/preferences.rs:479-485`, `crates/swap-discord/src/gateway.rs:1152` |
| S5 | `crates/swap-engine/src/cohost.rs:185-216` |
| S6 | `crates/swap-engine/src/preferences.rs:316-333, 669-673` |
| S7 | `crates/swap-engine/src/preferences.rs:214` |

## Not checked

- The live Discord client's announcement of an in-place edit
  (`update_interaction_message`, `port.rs:354-362`) and of a new ephemeral
  message. This is client behaviour, not app behaviour; the copy is
  self-contained so the failure is an announcement gap, not a dead end.
- VoiceOver on iOS and TalkBack on Android; the review follows the documented
  NVDA/JAWS component tree (button = label + "button", select = "combo box" +
  placeholder).
- Rate-limit and fallback paths add no labels, so they add no findings; the
  private-thread fallback reuses the same builders (`delivery.rs:900-1000`).
- Localised labels: none exist, so no risk of a label shrinking to an emoji or
  a bare number in translation.
