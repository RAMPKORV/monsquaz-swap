# UX and copy rules

The vibe is restrained tracker-retro Monsquaz, but the job is serious: people need to know
what to do, when, and what is private. Clarity wins over cleverness.

## Voice

- Warm, a little irreverent, never mean. No public shaming for lateness or
  skipping.
- Every instruction follows ASD-STE100 (`ai-rules/STE.md`): short, active, one
  action per sentence. The playful voice is allowed around the instruction.
- Short sentences. One primary action per message.
- Use the event's language: seed, track, handoff, claim, skip, fill-in, reveal.
- Never imply perfect anonymity. Say: "Anonymous from other participants until
  the reveal. The host can see the mapping."
- Do not use ASCII art in critical instructions; it breaks screen readers.
- Localize dates/times. In Discord, every time is a Discord timestamp (`<t:SECONDS:f>`), so each reader sees their own zone. Never print a raw epoch or a time labelled UTC to a participant.

## Discord copy patterns

**Offer (DM):**
> Track `S7F3A` is yours if you want it.
> Claim within 24h; the deadline starts when you claim.
> [Claim] [Not now]

**After claim:**
> Claimed. `S7F3A.it` is attached. Due <t:...:F> (<t:...:R>).
> [Submit] [Skip] [Need more time]

**Reminder:**
> 6h left on `S7F3A`. [Still working] [Need +6h] [Skip]
> Quiet hours respected. You get one nudge after the quiet hours, at the latest
> step, and one at the deadline.

**Deadline passed:**
> The deadline passed on `S7F3A`. The host has been notified.
> [Finishing today] [Need an extension] [Skip]

**Skip after claim:**
> Skipped. The track goes back unchanged, and you will not receive it again.
> Your past credits are kept. You can leave the event now if you need to.

**No eligible fill-in / pass-through:**
> No one could take this turn. The track moves on unchanged. This is not a
> failure; the chain continues.

**Reveal:**
> The album is out. Here is who touched what, in order. Thank you for making
> something none of us could have made alone.

Rules for messages:
- Never include another participant's name in a private offer/submission DM.
- Use Discord timestamps for local time; avoid hard-coded timezone names.
- Buttons for the primary action; never require a typed command to submit.
- Aggregate public progress only ("Round 3 underway · next release in 6h").
- A quiet hours window is respected for non-urgent DMs; deadline prompts are
  scheduled earlier, not at 3am.

## Host app

- **Mission control** shows one next action, the event state, bot health, at-risk
  participants, and pending decisions. Avoid a wall of metrics.
- **Warnings** say what will happen, why, and the fix. Soft warnings for fun,
  size, overcrowding; hard blocks only for invariants.
- **Destructive actions** (reveal, replan, delete, restore) require a typed
  confirmation or a two-step dialog with consequences.
- **Status** uses text + icon + color, never color alone.
- **Stream-safe mode** is prominent before the reveal stream; it hides mapping
  and redacts IDs.
- **Empty states** explain the next step; do not show a blank table.
- **Errors** say what happened, what to do, and a copyable code. No stack traces,
  paths, tokens, or raw Discord payloads.
- **Accessibility:** WCAG AA contrast, keyboard navigation, focus rings, reduced
  motion, semantic headings, screen-reader labels, 200% zoom.
- **Toasts:** A confirmation closes itself after five seconds. The timer stops
  while the pointer is over the toast or focus is inside it. A warning or an
  error stays until the host closes it. A view change or a dialog clears a
  confirmation, not a warning or an error.
- **Theme:** dark tracker-retro default, light peer theme; bundled fonts only.

### Simplification

- Do not ask for a value the app knows or can derive. Carry the caller's
  context into the action.
- Do not ask for an opaque ID, a track code, or a round number. Use an inline
  action, a picker, or a default.
- No slash command takes an option (D-086). Show every choice as buttons, one
  step at a time. Free text uses a button that opens a modal with one field.
- Classify every field, step, dialog, command, and confirmation: `REMOVE`,
  `DERIVE`, `DEFAULT`, `CARRY`, `PICK`, or `KEEP`.
- Prefer an action on the object (cell, card, row) over a form that describes
  the object again.
- Confirm only an irreversible action, once, with the consequence. A
  reversible action gets undo, not a confirmation.
- If a human coder would reject the interaction as unnecessary, remove it
  before review.

### UX contract

D-079 makes friction a code-level contract.

- Every field declares provenance: `user`, `derived`, `default`, `carried`, or
  `picked`. Only `user` and `picked` fields render an input.
- Every action carries its target. No form asks for a track code, a round
  number, an opaque ID, or a known value.
- Actions are a typed registry with target, precondition, label,
  irreversibility, confirmation or undo, and handler.
- Host and participant copy is in a catalog with typed variables. Use Discord
  `<t:...>` timestamps. Do not print raw epochs, opaque IDs, or implementation
  words.
- An action-agreement test checks that an action the UI enables succeeds and
  an action the UI disables is refused or absent.
- Setup to Round 1, fill-in, and reveal have step bounds. A regression fails.
- Run one 5-user think-aloud before the first real event. Structural checks do
  not measure comprehension, cognitive load, or trust.

## Fun without pressure

- A host-only fun score is a planning aid. Do not show it to participants as a
  grade.
- Post-event stats celebrate effort (edits, rescues, longest chain) without
  ranking people.
- Fill-ins get credit, not a "rescue" label in public.
- Skips are private by default; the reveal shows anonymous gaps unless the host
  chooses otherwise.
- The reveal is a show: lineage, R1 vs final, credits, a big thank-you. Keep it
  generous.

## Copy checklist

- Does the user know the next action in one read?
- Is the deadline in their local time?
- Is anything that should be private visible?
- Is a skip/leave framed without shame?
- Does an error tell them how to fix it? An error names the cause and the fix
  once, never repeats its heading, and never suggests a retry that cannot work.
- Would a first-time participant understand "claim" vs "submit"?
- Does the flow ask for anything the app already knows?
- Is this the shortest flow that keeps the functionality?
- Does any field or step fail the `REMOVE`/`DERIVE`/`DEFAULT`/`CARRY`/`PICK`/`KEEP` test?

## UI quality gate

Every UI issue must produce visual evidence. The app must look intentional, calm,
and consistent. It must not look like a generated admin template.

### Design system

ADR 0009 is the contract. `ai-rules/DESIGN.md` has the rules and the gate.

- Spacing: 0, 4, 8, 12, 16, 24, 32, 48, 64 px. Do not invent values.
- Type: 12, 13, 14, 16, 20, 24, 32, 44 px through the `--text-*` tokens.
  Nothing renders below 12 px. Body text is 14 px with line-height 1.5.
- Weights: 400, 600, and 800. Weight 900 is for the wordmark only.
- Radius: 4 px for controls and chips, 8 px for cards, dialogs, and popovers,
  999 px for pills. Shadows: `--shadow-popover` and `--shadow-dialog`.
- Fonts: Archivo for text, page titles at 112% width. IBM Plex Mono 500 for
  track codes, round labels, and times in tables. Use tabular figures where
  numbers align.
- Color: green is the action color. Pink is for the mark and the reveal only.
- One density mode by default. Tables may use 13 px secondary text, but rows
  must remain readable.
- Use CSS grid/flex and shared gaps. Do not position with magic margins.
- Buttons have a clear hierarchy: primary (green fill), secondary (outline),
  quiet (text with a hover background), danger (danger outline).
- Every control has a target of at least 24×24 px.
- Status uses the `StatusChip` triple: icon, text, and color. Never color
  alone.
- Use `Eyebrow` for uppercase meta labels and `Code` for track codes.
- Icons are from one set. Do not mix emoji and line icons in the same control.
- Use real sample data in screenshots. No lorem ipsum, no "Item 1", no
  `user-01` handles.

### Layout and density

- One primary action per view. Secondary actions are visibly secondary.
- Maximum two levels of nested cards. Avoid a card inside a card inside a card.
- Tables show the columns the host needs. Move the rest into a detail panel.
- Long text wraps; it does not overflow. Truncate only with a tooltip or detail.
- No horizontal scroll at 1024 px unless the content is a real matrix.
- Every empty state explains the next action.
- Every loading state avoids layout shift.
- Every error state keeps the user's work and offers a fix.
- A notice that names a control must show that control inside the notice, on
  the same row where it fits and under the text at 640 px. Never name an action
  that lives elsewhere on the screen.

### Screenshots, review waves, and reject list

`docs/UI_REVIEW.md` owns the screenshot matrix, the view list, the review
waves, the finding format, and the reject list. Do not copy them here.
`ai-rules/DESIGN.md` owns the deterministic design gate. The skill
`ai-rules/skills/design-review/SKILL.md` explains how to run the waves.
