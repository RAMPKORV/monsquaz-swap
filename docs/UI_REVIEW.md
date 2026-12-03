# UI review plan

The host UI must be beautiful, calm, and easy to understand. It must not look
like a generic generated admin panel. This file is the review contract. It is
the single owner of the screenshot matrix, the review waves, the finding format,
and the reject list. `ai-rules/UX.md` owns the voice, copy, and layout rules.

## Screenshot inventory

Capture each view in the required states. Use realistic sample data.

| View | Empty | Loading | Populated | Error | Long/dense | 1024 px |
|---|---|---|---|---|---|---|
| Setup wizard | yes | yes | yes | yes | n/a | yes |
| Mission control | yes | yes | yes | yes | yes | yes |
| Event wizard | yes | yes | yes | yes | yes | yes |
| Participant manager | yes | yes | yes | yes | yes | yes |
| Schedule planner (matrix) | yes | yes | yes | yes | yes | yes |
| Schedule planner (graph) | yes | yes | yes | yes | yes | yes |
| Round board | yes | yes | yes | yes | yes | yes |
| File browser | yes | yes | yes | yes | yes | yes |
| Audit log | yes | yes | yes | yes | yes | yes |
| Reveal presenter | yes | yes | yes | yes | yes | yes |
| Handover sheet (print) | n/a | n/a | yes | n/a | yes | yes |
| Compare before/after (A/B player, D-123) | yes | n/a | yes | n/a | n/a | yes |
| Export/reveal package | yes | yes | yes | yes | n/a | yes |
| Settings | yes | n/a | yes | yes | yes | yes |
| Backups and restore (Settings) | yes | yes | yes | yes | yes | yes |
| Logs | n/a | yes | yes | yes | yes | yes |
| Dry run (MSW-122; not built) | yes | yes | yes | yes | yes | yes |

Capture every state at 1280×800 and at the 1024×700 minimum. Use a
deterministic seed and sample data. Store curated screenshots under
`docs/ui/screens/` and name them by view and state.

Also capture:

- the setup page with an event: unlocked, locked, and one refused field, in
  dark and light at 1280, 1024, and 640 px (MSW-202);
- the setup wizard scrolled to the bottom at 1280, 1024, and 640, dark and
  light, so the sticky action bar shows its reserved space;
- a toast over a wizard with a sticky action bar, to show that it clears the
  primary action;
- the reveal presenter with names hidden, showing the host tools;
- dark and light theme for every populated view;
- 640 px wide states for mission, participants, setup, and the planner;
- 200% zoom for the mission control, planner, participant table, and reveal,
  with the matrix, table, and rail in view, not only the page header;
- the reveal presenter in stream-safe mode;
- a destructive confirmation;
- a blocked/infeasible schedule;
- a bot-offline state;
- the compare before/after dialog from mission control (dark and light, 1280
  and 640 px) and from the reveal versions list, and the Host files card with
  the handover sheet and the runbook (D-123), in rounds and in queue mode
  (D-124);
- the phase stepper labels at 640 px and 200% zoom (D-124);
- Hide names on mission control with the event facts, the pack review, and the
  decision titles masked (D-124);
- the Reopen Round 1 confirmation over a draft schedule, and the same card
  with Reopen as a secondary action (D-124);
- the queue reveal preview while tracks are still out, with Publish off and
  each track named (D-124);
- the Stop the queue confirmation on mission control and on the blocked reveal
  card, with the still-out count (D-125);
- the participant menu after the lock, with away dates as a pointer to Pause
  offers (D-125);
- Hide names in the Publish dialog blockers and in the restore preview, with
  no person name and distinct labels (D-125);
- queue setup with the open schedule history copy, the pack post in the
  announcement channel, and the pack review ask disabled after the close
  (D-125);
- a stopped queue with an open turn: the Mission control title-deadline line
  and the blocked reveal preview, with Publish off and the open turns named
  (D-126);
- the Queue page running and stopped, with Send now, Stop, and the reveal
  (R7 host);
- the paused event's participant row, with the due time on hold (D-126);
- Hide names on Mission control and Participants, with the privacy line
  replaced by the screen-sharing sentence (R7 host).

## Deterministic gate

Run `scripts/design-check.sh` before the review waves. It renders the page
matrix at 1280×800, 1024×700, and 640×400, checks overflow and clipping with
Refract, checks text contrast and keyboard focus with Playwright, and checks
the CSS policy in `design/policy.json`. The `shell` rule also checks that the
side menu, the top bar, and the band stay in the viewport before and after the
content scrolls. It also checks overlap: a text box must not paint over a
button or an input. The `overlap-fixture-fail` and `overlap-fixture-pass`
pages prove that rule on every run. Existing accepted debt lives in
`design/baseline.json`. The rules and the change process are in
`ai-rules/DESIGN.md`. Use `scripts/design-check.sh --only <page>` to run one
page while you work.

The review waves do not replace the gate. The gate does not replace the review
waves. A screenshot can show a beautiful layout with a clipped control; the
gate can pass a layout with a weak hierarchy.

`scripts/pixel-diff.sh BASE [HEAD]` compares two commits screen by screen. It
uses the harness from HEAD for both trees, because the harness is the
instrument, not the product. A screen passes when at most 8 pixels differ by
more than the 1% colour fuzz, which is Chromium anti-aliasing noise on a glyph
or a rounded corner; any real change moves far more. The harness is
deterministic, so `scripts/pixel-diff.sh HEAD HEAD` reports 0 changed screens;
`scripts/pixel-diff-selftest.sh` runs that control, and `scripts/check.sh` runs
the self-test as a hard gate. It skips with a printed reason when no browser or
tool is available (MSW-256).

## Review waves

Each wave uses a fresh reviewer with no memory of building the UI. Give the
reviewer the screenshots, the user task, and the relevant event rules. Run at
least the first three waves for every UI issue. The procedure is in
`ai-rules/skills/design-review/SKILL.md`.

### Wave 1 — Visual design

Check:

- alignment on a shared grid;
- consistent spacing scale;
- one clear hierarchy per screen;
- density: not crowded, not wasteful;
- typography and line length;
- color, contrast, and status coding;
- overflow, truncation, and wrapping;
- the side menu and the top bar stay in place; only the content scrolls;
- responsive behavior at 1024 px;
- consistency of cards, tables, buttons, tabs, and modals;
- no nested scrollbars or card-inside-card-inside-card.

### Wave 2 — UX and copy

Check:

- the next action is obvious;
- the host can recover from an error;
- a notice that names a control shows that control inside the notice (same
  row where it fits, under the text at 640 px), never elsewhere on the screen;
- empty states explain what to do;
- destructive actions confirm consequences;
- jargon is defined;
- a first-time host can complete the main journey;
- no public shaming or pressure;
- the reveal feels generous and clear;
- no field asks for a value the app knows, an opaque ID, a track code, or a
  round number;
- the caller's context is carried into the action, not entered again;
- the host can act where the schedule is visible;
- a confirmation toast expires by itself, and a warning or an error stays until
  the host dismisses it;
- the flow is the shortest flow that keeps the functionality.

### UX contract checks

The UX contract in D-079 is a blocking check, not advice. The host copy catalog exists in `ui/src/copy.ts` (MSW-176): each host state in the guidance model names its message and its one primary action, or an explicit waiting state. `ui/src/copy-agreement.test.ts` checks every state against `specs/tla/SwapGuidance.tla` and every primary against the exported commands in `ui/src/data/client.ts`. The action registry and the step-bound tests do not exist yet. Treat a claim that the lint fails as unverified until they do.

- Every field declares provenance: `user`, `derived`, `default`, `carried`, or
  `picked`. Only `user` and `picked` fields render an input.
- Every command and action carries a typed target. No form asks for a track
  code, a round number, an opaque ID, or a known value.
- Every action is a typed registry entry with target, precondition, label,
  irreversibility, confirmation or undo, and handler. The lint fails on a
  string dispatch or an unhandled primary action.
- Host and participant copy is in the catalog with typed variables and Discord
  timestamps. The lint fails on a raw epoch, opaque ID, or implementation word.
- The action-agreement test and the three flow step bounds (setup to Round 1,
  fill-in, reveal) pass.
- A missing provenance, a known-value field, an unhandled primary action, an
  enabled action the engine refuses, a raw timestamp, or a step regression is a
  `must-fix`.

### Wave 3 — Accessibility

Check:

- contrast, focus order, keyboard path, and visible focus;
- screen-reader labels;
- no color-only status;
- 200% zoom without loss;
- reduced motion;
- touch targets;
- localization-ready strings.

### Wave 3b — AI-slop and template look (unslop-anything)

Run the `unslop-anything` skill (installed at `~/.agents/skills/unslop-anything`)
as an independent reviewer on the captured matrix. It answers one question the
other waves do not ask: does this look like a generated app rather than this
app?

Check:

- the detector: `npx unslop-anything detect --json ui/src`, every finding with
  its rule id and line (purple gradients, nested cards, decorative status dots,
  gradient text, glow shadows, emoji icons, unvirtualized lists, invented
  stats, "Oops! Something went wrong", tracked-caps eyebrows, tinted icon
  squares, `transition-all`, cards that grow on hover);
- the screens: the tasteful default (white cards, thin gray borders, one blue
  accent, a dot beside every label) is a finding when it makes two different
  states look alike;
- the review-derived complaints that a design pass can fix: a control that
  moved or vanished, a popup in the way, a label that lies, text that ignores
  the user's font size.

A finding is a `must-fix` when it hides a state, lies about it, or blocks the
task; otherwise `should-fix`. Keep a chart at `.unslop-anything/chart.md` for
the choices that are deliberate brand, so a later treatment does not flatten
them. The detector is wired into `scripts/check.sh` through
`scripts/slop-check.sh` once the baseline is clean; until then it runs as a
review step and the findings are recorded in `docs/ui/reviews/`.

### Wave 4 — Final polish (M8)

Repeat the matrix after the full event loop exists. Check density at real data
volume (40 participants, 20 tracks, 10 rounds), the reveal presenter on a
projector, and the stream-safe mode.

## Stop condition

One clean round is not enough. After each simplification wave, run fresh
critical host, participant, settings, and interaction reviews. Fix every
`must-fix` and re-capture. Stop only when:

- two consecutive fresh rounds find no `must-fix`;
- no D-077 or D-079 violation remains;
- every `should-fix` is fixed or accepted with a recorded reason.

A think-aloud study is not a gate (D-119). The owner runs one real event with
the community before the release.

A repeated defect class is a process failure. Do not mark the UI done until the
stop condition is met.

## Human in the loop

The human reviews the UI at every checkpoint. The agent does not continue
without the human.

1. At every UI checkpoint, the agent captures fresh screenshots of the
   affected views.
2. The agent publishes the screenshots to the shared review gallery for the
   human.
3. The agent continues only after the human approves the checkpoint or writes
   a comment in the gallery. The agent must not treat its own publication as
   approval.
4. When a visual choice is open, the agent renders 2 or 3 variants (A, B, C)
   as screenshots.
5. The agent publishes the variants and asks the human to choose one. The
   agent must not choose silently.
6. Before the next iteration, the agent reads the human's comments in the
   gallery.
7. The agent fixes or answers every comment in the next iteration.

A UI checkpoint is the end of each review wave, a visual choice, and the end
of the UI issue.

The review gallery is a private page. The repository is public, so the docs
must not contain the gallery link.

- The orchestrating agent publishes the checkpoint screenshots to the private
  review gallery.
- The orchestrating agent puts the gallery link in the PR body.
- `docs/ui/screens/` keeps the curated screenshots that the change commits.

## Finding format

```
view | state | severity (must-fix / should-fix / nit) | problem | suggested fix | screenshot
```

Record findings in the tracker under the UI issue. Fix every must-fix. Re-run
the review. Do not close the issue until the latest wave has no must-fix.

## Reject list

- Misaligned labels or inputs.
- Inconsistent gaps between sections.
- Crowded tables with no detail view.
- More than one primary action.
- Placeholder data in a review screenshot.
- Modal inside modal.
- Scrollbar inside scrollbar.
- A graph or chart that does not explain itself.
- Playful styling that hides the next action.
- A screen that only works at one width.
- A screenshot from an older build presented as evidence.
- A Mission control next call below the round card or the seed card. The next
  call comes first on every phase.

## Recurring defect classes

Every finding carries one class from this list. A class that appears in two
rounds must become a linter, a test, or a workflow step in the same pull
request. Prose is not a fix.

| Class | Owner artifact |
|---|---|
| Copy names a control, mode, or capability that does not exist | the copy catalog and the action registry when it exists |
| Screenshot shows a state the engine cannot reach | the fixture verifier and engine-generated fixtures |
| One concept, several names | `docs/ui/terms.md` and `scripts/copy-lint.mjs` |
| A describedby, label, or name does not resolve | the axe gate in `scripts/design-check.mjs` |
| Contrast measured without composed opacity | the contrast gate |
| The same decision offered twice, or two primaries | the hierarchy review; no count linter, because a second primary is legitimate on some screens |
| Evidence is stale, duplicated, or the wrong size | `scripts/evidence-check.mjs` |
| Lost stack rule or cramped rhythm: a label touches its help, a control touches its help, or the next label sits as close as the help | `text-rhythm` and the subject-rule `unstyled-class` check in `scripts/design-check.mjs` (MSW-174) |
| The shell scrolls with the page, so the menu or the top bar leaves the viewport | the `shell` rule in `scripts/design-check.mjs` and its must-fail fixture page |
| A long value escapes its track and paints under a control | the overlap rule in `scripts/design-check.mjs`, with the `overlap-fixture-*` self-test pages |
| A raw Discord id, url, or path appears on screen | the D-077 pass in the review waves; the id stays internal |

## Review rounds

- A review header names the build SHA and the capture command. Evidence without
  a build SHA is not evidence.
- A reviewer gets the running build URL and the scenario id, not only PNGs. Tab
  the page, read the DOM, and check that the state is reachable.
- One reviewer per round verifies fixtures only: is this state reachable by the
  engine, and does the screenshot match the DOM text?
- Mark a self-review as `Self-review`. It does not count toward the two clean
  rounds.

Reject list additions (2026-11-29, from live host testing):

- A raw opaque value on screen or typed into a field: a Discord user or guild
  id, a track code, a round number, or any value the app already knows.
- A message that repeats its own heading, or an error that does not name the
  cause and the fix once.
- A notice that names a control that is somewhere else on the screen.
- A control that offers a value the system refuses later, or a numeric choice
  with no way to type the real number.
- Two blocks of text or a text block and a control that overlap, or a shell
  region (sidebar, topbar) that scrolls away from the content.
- A confirmation that never leaves, or an error that disappears before it can
  be read.
- A primary button that does nothing, or that creates a second object without
  saying so (for example "Create event" while an event exists).
