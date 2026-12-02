# Design policy and the deterministic design gate

Read this file before you change a shared component, a layout, a token, or a
page-level style. The design gate makes the rules testable. The rules stay
adjustable, but a locked rule is a contract.

## Current status

- **Locked:** color tokens, no `!important`, WCAG AA text contrast, visible
  keyboard focus, the Refract overflow findings, the spacing, type, and radius
  scales, the 12px type floor, one primary button, copy hygiene, one date
  formatter, the 24px target size, the status triple, the pink scope, the
  text rhythm, the subject-rule check for class names, and the shell zones.
- **Advisory:** shadow tokens and reduced motion.
- ADR 0009 (D-046, D-047, D-048) sets the current identity, scales, and gate
  rules. It supersedes ADR 0006. A reviewed exception needs a baseline entry
  with a reason and an issue or an expiry.

Agents may change an advisory rule, fix code, or add a page to the matrix in a
normal pull request. Agents must not silently weaken a locked rule. A locked
rule change needs a tracker decision or an ADR, a policy diff, a baseline diff,
and a re-run of the gate.

## Source of truth

| File | Purpose |
|---|---|
| `design/policy.json` | Machine-readable rules and status. The gate reads this file. |
| `design/pages.json` | Page matrix, enforced viewports, and which pages get contrast and focus checks. |
| `design/baseline.json` | Reviewed existing debt. The gate fails on new or worse findings. |
| `design/refract.lock.json` | Pinned Refract commit. Refract is pre-release. |
| `ui/src/styles/_tokens.scss` `:root` and `[data-theme="light"]` | Design tokens. Raw colors are allowed only here. |

## Principles

1. The host works at 1024×700 and at 200% zoom. The gate renders 1280×800,
   1024×700, and 640×400.
2. No horizontal overflow, no clipped element, and no hard-clipped text without
   an ellipsis at any enforced viewport.
3. Color comes from a token. A raw hex, `rgb()`, or `hsl()` value outside a
   token block is a locked violation.
4. Do not use `!important`. Fix the component or the selector.
5. Visible text meets WCAG AA: 4.5:1 for normal text, 3:1 for large text.
6. Every keyboard-focusable control shows a visible focus indicator.
7. Use the spacing, type, radius, and shadow scales. The spacing, type, and
   radius scales are locked. Shadow tokens are advisory. A reviewed exception
   needs a baseline entry with a reason and an issue or an expiry.
   - Type: 12, 13, 14, 16, 20, 24, 32, 44 px. Use the `--text-*` tokens.
     Nothing renders below 12 px.
   - Spacing: 0, 4, 8, 12, 16, 24, 32, 48, 64 px.
   - Radius: 4 px for controls and chips, 8 px for cards, dialogs, and
     popovers, 999 px for pills.
   - Shadow: `--shadow-popover` and `--shadow-dialog` only.
8. Respect `prefers-reduced-motion` for every animation or transition.
9. Empty, loading, error, long-content, and dense states are part of the
   design. They belong in the page matrix when the view can show them.
10. The host UI is a desktop tool. Do not add mobile-only patterns. The 640×400
    capture exists to prove zoom and reflow, not a phone layout.
11. A page shows one primary button. An open dialog shows one primary button.
12. Every visible control has a box of at least 24×24 px. An inline text link
    in a sentence is exempt.
13. A status shows an icon, text, and color. Use `StatusChip`. Never use color
    alone. A resting or fixed state (Ready, Connected, Locked, Published, Bot
    ok, a mode name) is neutral: text color with its icon, no green. Green
    marks an action, a choice, or a change, so a screen of green means a
    screen of things to press (amended in cycle 5).
14. Format every date and time with `ui/src/format.ts`. Show the zone once, in
    the event facts or the status popover.
15. Visible copy has no snake_case outside `code` and `kbd`, no placeholder
    data, and no `should`, `etc.`, `e.g.`, `i.e.`, or `and/or`.
16. Brand pink belongs to the mark and the reveal. Green is the action color,
    and it marks the current choice (the pressed chip, the current nav item,
    the focus ring). It does not mark a resting status (rule 13).
17. Text keeps the spacing rhythm (`text-rhythm`, locked). See below.
18. Every class name in TSX has a base rule that styles it as the subject
    (`unstyled-class`, locked). A rule such as `.error-code code` or
    `.seed-round-row .field` does not count. A hook class needs an `allow`
    entry with a reason in `design/policy.json`.
19. The shell never scrolls. The side menu has three zones: the top menu
    (Mission control), the event-step zone, and the bottom utilities (Audit
    log and Settings). The viewport keeps the top and bottom zones. Only the
    event-step zone scrolls, and only when the window is too short. The main
    content is the only page-level scroller. The top bar and the band never
    scroll away. At 640 px the zones form one horizontal strip, the event
    steps scroll sideways, and the utilities stay reachable. The `shell` rule
    in the gate checks this at 1280 and 1024. A known-bad fixture page proves
    that the rule fires when the menu scrolls out.
20. Text never paints over a control. A value track gives way, and the text
    wraps. See "Overlap" below.
21. A fixed or sticky element must not cover the end of the scrolling content
    (`fixed-overlay`, locked). See below.
22. Every theme declares the same custom-property names (`token-parity`,
    locked). A name that intentionally exists in one theme needs a dated
    exemption with a reason in `scripts/token-parity.mjs`. A stale exemption
    fails.

## Text rhythm

A label, its control, and its help are one group. Groups are farther apart
than the items inside them. The gate measures the rendered boxes of every page
in `design/pages.json` at 1280x800 and 1024x700.

| Relation | Token | px |
|---|---|---|
| Label to control, control to help, title to subtitle | `--space-1` | 4 |
| Paragraph to paragraph, action row to its note | `--space-2` | 8 |
| Group to group in a card body, dialog body, or fieldset | `--space-3` | 12 |
| Setting row padding (each side of the divider) | `--space-3` | 12 |
| Dense data row padding (facts, activity, rounds, credits) | `--space-2` | 8 |
| Body to action row, field to field in a form grid | `--space-4` | 16 |

- One rule makes every label + control + help stack: the "vertical stack 4"
  list in `App.css`. Add a new stack class there. Do not give a stack its own
  `gap` or margins.
- One rule makes the card body: `.card > * + *`. Do not add `margin-top` to a
  card child. A child that needs 16 px is an action row in the same rule.
- A short window may tighten the frame. It must not tighten a group gap below
  12 px.

What the gate checks (`scripts/design-rules.mjs`, `rhythmVerdicts`):

- A label, legend, heading, term, summary, or eyebrow starts a group. It sits
  at least 12 px below the group above, or at least 12 px from each side of a
  rule line. A box edge (a card or a bordered box) is not a rule line.
- That gap is at least twice the gap from the label to its own help or control,
  when that gap is under 12 px.
- Inside a group, adjacent boxes are at least 2 px apart. A lost stack rule
  shows up as a 0 px gap.
- A paragraph after a paragraph is at least 8 px below it. A dense list (for
  example `dl.facts` or `.rounds__list`) needs 4 px.
- The gate first renders `design/fixtures/text-rhythm-cramped.html` and
  `text-rhythm-fixed.html`. The cramped page must fail and the fixed page must
  pass, or the gate fails.
- An exception is an `allow` entry under `text-rhythm` with the pattern from
  the finding and a reason. `data-rhythm="ignore"` marks decorative content.

## Overlap

An unbreakable value escapes its grid or flex track and paints over the
neighbour. A Discord id, an invite url, a folder path, or a bot name with no
space is the usual cause. The overlap rule catches the class, not one row.

- A text box that is not inside an interactive control must not intersect a
  visible button, link, input, select, textarea, or summary. The finding names
  the page, the text selector, the control selector, and both rects.
- Only the same paint layer counts. A dialog, a popover, or a raised sticky
  header above the page may cover text legally.
- Text that is clipped out of its scroll container or hidden by a closed
  `details` is not painted, so it cannot collide.
- The gate measures the painted extent of the text with a range, not the box.
  An overflowing token keeps the box narrow and paints wide.
- Copy containers take `min-width: 0`. A value that can be an id, a url, or a
  path wraps with `overflow-wrap: anywhere`, or truncates with an ellipsis when
  one line is the design. An action group never squeezes a value track below
  readability; it wraps below the value instead.
- Two fixture pages prove the rule on every run. `overlap-fixture-fail` must
  report a collision and `overlap-fixture-pass` must report none. A rule that
  stops working fails the gate as `rule-self-test`.
- The UI never prints a raw Discord id (D-077). Show the name, keep the id
  internal.

## Fixed overlays

A fixed or sticky element that floats over the page hides what scrolls under
it. The gate (`fixed-overlay`) scrolls every page to its end at 1280x800,
1024x700, and 640x400, then measures each fixed or sticky overlay against the
text nodes and controls that belong to the scrolling content.

- The overlay must not cover a text node or a control at the end of the
  scroll. At that point the content cannot move up again, so the covered part
  stays hidden.
- An overlay that pins to the top, such as a table header, is not a hit: the
  rows beneath it scroll into reach. A dialog, a backdrop, the command
  palette, a row menu, and the skip link are not page overlays.
- A sticky footer reserves its height: the scrolling view sets its bottom
  padding to the footer height, so the last help line scrolls clear. A toast
  takes its own layout row and never floats over the page.
- The gate first renders `design/fixtures/fixed-overlay-covered.html` and
  `fixed-overlay-clear.html`. The covered page must fail and the clear page
  must pass, or the gate fails.
- An exception is an `allow` entry under `fixed-overlay` with the pattern from
  the finding and a reason.

## Identity

The identity is a restrained tracker-retro Monsquaz look (D-046). Keep it calm
and professional.

- Green-tinted neutrals. Dark is the default. Light is a peer theme.
- The primary button is arrow green `#1de376` with dark ink in both themes.
- The 3 px band of seven hard-stop greens sits under the top bar. It is the
  only decorative element. It does not move.
- The mark is a pink down-arrow and a green up-arrow. The wordmark is Archivo
  at 125% width, weight 900, uppercase.
- Page titles use Archivo at 112% width, weight 800. Body text is Archivo at
  100% width. IBM Plex Mono 500 is for track codes, round labels, times in
  tables, and pattern rows.
- Do not use animation gimmicks, a mascot, or photo imagery.

## Commands

```bash
scripts/design-check.sh                 # full gate
scripts/design-check.sh --only mission  # one page of the matrix
scripts/design-check.sh --update-baseline --baseline-issue MSW-###
scripts/install-refract.sh              # build the pinned Refract CLI only
node --test scripts/design-rules.test.mjs scripts/tests/design-runs.test.mjs  # unit tests
```

`scripts/check.sh` runs the design gate. CI runs it in the `design` job. The
worktree finish check runs it through `scripts/check.sh`.

The gate uses one browser for the whole matrix. Every browser step has a
deadline that names the page and the step. `DESIGN_STEP_TIMEOUT` (seconds,
default 30) sets a step deadline. `DESIGN_CONCURRENCY` (default 3) sets how
many pages run at one time. `DESIGN_TOTAL_TIMEOUT` (seconds, default 900) stops
the whole gate. Use `--only <page>` for one page, or `--only a,b` for a few.
A stopped step fails with `page: step did not finish within Ns`; it never waits
without a limit.

## Baseline policy

The baseline is reviewed debt, not a mute button.

- Every entry has a `reason` and either an `issue` or an `expires` date.
- `--update-baseline` preserves existing reasons and issues. New entries use
  the `--baseline-issue` value. If it is `UNASSIGNED`, the next check fails.
- An expired entry fails while the finding still exists.
- Remove an entry when the finding is fixed. Do not lower a count to make a
  regression pass.
- Review the baseline diff like code. A large unexplained baseline increase is
  a design regression.
- Do not baseline an overlap finding. The layout is wrong, so fix the container.

## Changing a rule

1. Edit `design/policy.json`. Keep the description and rationale current.
2. If the rule controls a new finding type, add it to `scripts/design-check.mjs`.
3. Run `scripts/design-check.sh`. Expect new failures if the rule is stricter.
4. Fix the code, or update the baseline with a reason, issue, and expiry.
5. For a locked rule, add a tracker decision or ADR. Link it in the pull
   request. The policy diff and the baseline diff show the contract change.

## Refract

Refract is pinned by commit because it is pre-release. The install script
builds it into `.cache/refract/<commit>` and installs Chromium through
Playwright. CI caches that directory. The gate imports the pinned
`collectFindings` and drives it with one Playwright browser for the whole
matrix; Refract's own `render` helper starts a browser for each page and
exhausts the renderer on a page matrix this size (MSW-173). To update Refract,
change the commit in `design/refract.lock.json`, update the cache key in
`.github/workflows/ci.yml`, run the gate, and review any new findings. Do not
commit the cache or `design/artifacts/`.

## False positives

Prefer a more precise selector or rule over an allowlist entry. If the finding
is real but accepted for now, add a baseline entry with a reason, an issue, and
an expiry. The expiry is the review date. Do not leave an entry without both an
issue and an expiry.

The focus walk presses Tab and requires a visible ring on every keyboard-operated
control. A heading, note or other element that receives focus on purpose
(`tabindex="-1"`, headings, `main`) is exempt: it is announced by the screen
reader and deliberately shows no ring. Removing the ring from a button must
still fail the gate.
