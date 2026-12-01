# CSS and SCSS standard

This standard applies to every stylesheet under `ui/src/`. It encodes D-081
and the design rules in D-029, D-046, D-047, and D-048. `ai-rules/DESIGN.md`
owns the gate policy. `docs/UI_REVIEW.md` owns the review waves. This document
owns the source structure.

The standard is normative. MSW-144 landed the split and the Stylelint gate on
2026-11-30. `ui/src/App.css` is gone. Do not add a second runtime token source.

## Order of work

MSW-099 rewrote the design scales and most of the stylesheet. After it merged:

1. Split the stylesheet without a visual change. **Done in MSW-144.**
2. Add Stylelint and make the structural rules block. **Done in MSW-144.**
3. Migrate spacing to the space tokens in batches.
4. Remove the unused tokens.
5. Lock the token rules after the last batch.

The split and the visual migration are separate changes. A split that changes
a pixel is a design change, not a refactor.

MSW-144 first split a copy of the stylesheet from an older `main`. That branch
went stale when `App.css` kept growing, so a second pass re-cut the split from
the stylesheet on `main` at `9a5773f8`. The partials are a contiguous slice of
that file, in its order. Do not hand-merge a partial into a newer stylesheet:
re-run the split.

## File layout

```text
ui/src/
  App.tsx
  App.scss                     entry point; @use only
  styles/
    _tokens.scss               :root and [data-theme="light"] only
    _breakpoints.scss          SCSS map; no CSS output
    _mixins.scss               the shared declaration patterns
  base/
    _fonts.scss
    _reset.scss
    _typography.scss
  shell/
    _app.scss
    _topbar.scss
    _sidebar.scss
    _content.scss
  components/
    _page-header.scss
    _button.scss
    _status-chip.scss
    _card.scss
    _state-panel.scss
    _form.scss
    _toggle.scss
    _choice-card.scss
    _filter.scss
    _table.scss
    _graph.scss
    _dialog.scss
    _picker.scss
    _dialog-footer.scss
    _dialog-actions.scss
    _toast.scss
    _skeleton.scss
    _palette.scss
    _layout.scss
    _choice.scss
    _review.scss
    _readiness.scss
    _warning.scss
    _zoned.scss
    _handover.scss
  views/
    _mission.scss
    _setup-wizard.scss
    _bot-setup.scss
    _bot-pairing.scss
    _audit.scss
    _people.scss
    _plan.scss
    _matrix.scss
    _planner.scss
    _reveal.scss
    _reveal-credits.scss
    _reveal-tools.scss
    _join.scss
    _setup-advanced.scss
    _queue.scss
    _rounds.scss
    _people-actions.scss
    _settings-backup.scss
    _restore.scss
  utilities/
    _static.scss
    _utilities.scss
    _responsive-1320.scss
    _responsive-1180.scss
    _responsive-1100.scss
    _responsive-900.scss
    _responsive-820.scss
    _responsive-720.scss
    _responsive-640.scss
```

Rules:

- `App.scss` is the only entry point. It uses the partials in cascade order:
  tokens, base, shell, components, views, utilities. That order is the original
  order of `App.css`. Do not reorder it without a screenshot review.
- The file name is the primary block. A shell or view partial can own the
  private blocks of that region. A block that another region uses moves to
  `components/` with its own file.
- A partial that emits CSS is used once. A partial with only mixins, functions,
  or placeholders emits nothing and is used many times.
- A partial name starts with `_`. Only the entry point has no underscore.
- `@forward` belongs in an index partial only. Do not re-export a partial that
  emits CSS.
- A view partial must not use another view partial. Move a shared pattern to
  `components/`.
- Keep a partial under 300 lines. Split by block before it grows.
- A media query block stays whole. Splitting one across partials would reorder
  its rules against the other media blocks.
- `ui/src/App.css` is removed. Do not add a second entry stylesheet.

## Tokens

Tokens are CSS custom properties. They are not SCSS variables.

- One token source exists: `styles/_tokens.scss`. It holds the `:root` and
  `[data-theme="light"]` blocks.
- Do not define a token in a component partial. Do not add a second runtime
  token source.
- The design gate compiles `App.scss` to `target/design/app.css` and reads the
  token blocks from that file. The token-parity check and the raw-color check
  work on the compiled CSS, so a token can live in no other place.
- `scripts/tests/token-parity.test.mjs` and `scripts/design-rules.test.mjs`
  read `ui/src/styles/_tokens.scss` directly. Keep the token blocks there.
- SCSS `$` variables are allowed only for compile-time values: breakpoints and
  variant maps. A variant map can hold a token reference such as
  `var(--mint)`. A `$` variable must not hold a raw color, space, radius, or
  font value.
- Name a token by its role, not by its value: `--surface`, `--text`,
  `--danger`, `--space-4`, `--radius-md`. Do not write `--blue-500` in a
  component.
- Raw hex, `rgb()`, `hsl()`, and named colors are allowed only inside a token
  block. Use `var(--token)` everywhere else.
- Derive alpha with `color-mix(in srgb, var(--danger) 10%, transparent)`. Do not
  add a raw color for a tint.
- Every semantic color and shadow token has a value in both the dark block and
  the light block. A theme-independent token, such as a font, space, radius, or
  motion token, lives only in `:root`. The light and dark blocks must have the
  same color token names.
- Set `color-scheme` in both blocks.
- A new color token adds both values in the same change. A removed token is
  removed from both blocks and from every use.
- Do not add a token that no component uses. The survey found 11 unused tokens.

Token groups:

| Group | Examples | Use |
|---|---|---|
| surface | `--bg`, `--surface`, `--field` | page, card, input |
| text | `--text`, `--muted`, `--faint` | body, secondary, disabled |
| line | `--line`, `--line-strong`, `--field-line` | borders and dividers |
| status | `--accent`, `--mint`, `--danger`, `--warn`, `--info` | action and state |
| space | `--space-1` to `--space-8` | padding, margin, gap |
| radius | `--radius-sm`, `--radius-md`, `--radius-lg` | corners |
| type | font family, size, weight, line height | text |
| motion | duration and easing | transition and animation |
| elevation | `--shadow-dialog` | overlay only |

MSW-099 owns the final token names and values. Use the names that it lands.
This document does not define a second set.

## Token families

A property family has one source. The gate fails a raw value in these
properties outside `styles/_tokens.scss`:

| Family | Tokens | Properties |
|---|---|---|
| colour | `--bg`, `--surface*`, `--text`, `--muted`, `--faint`, `--line*`, `--action*`, `--ok`, `--danger*`, `--warn*`, `--info*`, `--focus` | `color`, `background*`, `fill`, `stroke`, `border-*-color`, `outline-color` |
| space | `--space-1` to `--space-8` | `margin*`, `padding*`, `gap`, `row-gap`, `column-gap` |
| radius | `--radius-sm`, `--radius-md`, `--radius-pill` | `border-radius`, `border-*-radius` |
| type size | `--text-xs` to `--text-4xl` | `font-size` |
| tracking | `--tracking-normal`, `--tracking-wide`, `--tracking-eyebrow` | `letter-spacing` |
| weight | `--weight-regular` to `--weight-black` | `font-weight` |
| border width | `--border-hairline`, `--border-thin`, `--border-strong` | `border`, `border-width`, `border-*-width` |
| stacking | `--z-raised`, `--z-dropdown`, `--z-modal`, `--z-top` | `z-index` |
| elevation | `--shadow-popover`, `--shadow-dialog` | an overlay `box-shadow` |

Each scale, smallest step first:

| Scale | Steps |
|---|---|
| space | 4 8 12 16 24 32 48 64 |
| type size | 12 13 14 16 20 24 32 44 |
| radius | 4 8 999 |
| tracking | 0 0.04em 0.06em |
| weight | 400 500 600 800 900 |
| border width | 1 2 3 |
| stacking | 10 20 40 60 |

`--weight-black` exists for one display lockup, the brand wordmark, which also
sets `font-stretch: 125%`. It is not a heading weight.

`--z-top` is the skip link. `--z-modal` is the dialog backdrop. A dropdown
must stay under a modal, so `--z-dropdown` is the highest a menu may go.

`node scripts/scss-tokens.mjs` is the census. It lists every literal in a
token family, the rules that use it, and whether a token carries the value.

### How to add a token

A new literal is a design decision. It needs a token.

1. Run `node scripts/scss-tokens.mjs`. Read the values in use for the family.
2. If a token carries the value, use that token. A run of the census with
   `0` off-scale values means the family is clean.
3. If the family needs a step, add it to `_tokens.scss` once. Add the value to
   both theme blocks when the token is a colour. Name it by role.
4. Run `scripts/design-check.sh`. The contrast gate covers a new colour.
5. Record the new step in this table.

### A literal that must stay

A value that is genuinely one-off keeps a reason on its own line:

```scss
padding-right: 40px; // token-exempt: clearance for the row menu
```

`scripts/lint-scss.mjs` drops the strict-token finding on that line. A marker
with no reason after the colon does not count. `node scripts/scss-tokens.mjs`
counts the markers, so the list of exceptions stays visible. Do not use a
marker to keep a value that a token carries.

## Mixins

A mixin emits declarations in place. Use one when the pattern takes a
parameter, or when its block must keep its place in the cascade.

| Name | Purpose |
|---|---|
| `focus-ring($offset)` | the one visible focus style |
| `control($height)` | shared button and field box |
| `stack($gap)` | vertical flex with a token gap |
| `cluster($gap)` | horizontal flex with a token gap |
| `row($gap)` | horizontal flex that wraps, with a token gap |
| `truncate` | one-line ellipsis |
| `faint-mono-time` | faint monospaced timestamp or machine value |
| `reset-list` | a list with no marker, margin, or padding |
| `divided-row($padding)` | a row and the line above it |
| `media($name)` | one approved breakpoint |

```scss
@use "../mixins" as mx;

.button {
  @include mx.control(var(--control-height));
  @include mx.focus-ring(2px);
}

.panel__body {
  @include mx.stack(var(--space-3));
}
```

Rules:

- A mixin must not set a raw color. It takes a token or uses `currentColor`.
- A mixin must not emit a selector. It emits declarations only.
- A blockless `@include` emits declarations. It can sit anywhere those
  declarations belong in the block. In `order/order` it is unspecified.
- Write an empty line before a blockless include that follows a declaration.
  Stylelint `at-rule-empty-line-before` owns this rule.
- `@extend` is allowed only for a placeholder. Do not extend a concrete
  selector.
- `@extend` cannot cross a media query. Use a mixin for a responsive pattern.
- Do not create a mixin for one declaration. Use the declaration.
- Name a mixin for the pattern, not for its first caller.

## Placeholders for shared blocks

This stylesheet holds no placeholder and no `@extend`. The MSW-255 refactor
removed the placeholder file. It measured the cascade cost first and found the
mechanism unusable here.

A placeholder emits its block where the partial that holds it loads. That
partial loaded first, so `@extend` moved every user to the top of the cascade.
`scripts/scss-duplicates.mjs` reports the cost:

| Context | Duplicate blocks | Safe at the top |
|---|---|---|
| root | 59 | 0 |
| media query | 14 | not allowed |

Each of the 59 root blocks has a rule above it that sets the same property
family. A move to the top would let that rule win. Sass rejects `@extend`
across a media query. A placeholder that no rule extends emits nothing and is
dead code.

`truncate` and `visually-hidden` repeat in a mixin and in a class. `reset-list`
repeats in a mixin. One source each.

## Duplication report

`node scripts/scss-duplicates.mjs` reads the compiled stylesheet. It lists the
declaration blocks that two or more rules repeat, and the rules that hold one
declaration. It also lists the near duplicates where one value differs.

The report tracks the cascade for each duplicate block:

- **adjacent**: the rules are neighbours. One rule can replace them.
- **merge**: no rule between the two occurrences sets the same property family.
  A merge at the first occurrence keeps the result.
- **extend**: no rule before the last occurrence sets the same family. A
  placeholder at the top of the cascade keeps the result.
- **split**: a rule between the occurrences sets the same family. A merge can
  change the result, so the block stays where it is.

A property family is a property and its shorthand, such as `margin` and
`margin-top`. The report errs toward "split", which is safe.

## Variants with `@each`

Use `@each` over a map for a finite set of tone, size, or status variants.

```scss
$tones: (
  mint: var(--mint),
  danger: var(--danger),
  warn: var(--warn),
  info: var(--info),
);

@each $name, $color in $tones {
  .badge--#{$name} {
    color: $color;
  }
}
```

Rules:

- A variant map can hold token references such as `var(--mint)`. It must not
  hold a raw color.
- The existing `ButtonVariant` union in `ui/src/components.tsx` and the
  `.button--*` rules are grandfathered. The existing `StatusTone` union and the
  `.status--*` rules are grandfathered. Do not copy their hand-written lists
  into a third place.
- For a new variant, one source is authoritative: the SCSS `@each` map. Add
  the same name to the TypeScript union and a test that the two lists agree, or
  generate the TypeScript union from the map. Do not hand-maintain two
  independent lists.
- A new dynamic class name in TSX must come from a typed lookup map or a
  generated union member. The two current template literals
  (`button--${variant}` and `status--${tone}`) are grandfathered. Do not add
  another.
- Do not generate a selector that no markup uses. Add a component test for a
  new variant.
- Stylelint reads the source and cannot resolve an interpolated selector. Keep
  the interpolation pattern in one partial. The design gate checks the
  compiled CSS.
- `@for` is allowed only for a numeric scale. Prefer `@each` over a map.
- Do not use `@each` to generate a one-off class. Write the class.

## BEM and selectors

- A block is a component or a view. The file name is the primary block name.
- An element uses `block__element`. A modifier uses `block--modifier` or
  `block__element--modifier`.
- A block has one owning file. A shared block has its own file in
  `components/`. A private region block can live in its region partial. Do not
  style `.button` from `_dialog.scss`.
- Do not chain elements: `.card__header__title` is forbidden. Use one element
  level, or a new block.
- A modifier changes one property group. Do not mix layout and color in one
  modifier.
- A state class starts with `is-` or `has-`. Prefer an ARIA attribute or a
  `data-` attribute when CSS only needs the state.
- A utility starts with `u-` and lives in `utilities/`. Do not use a utility
  for a one-off component style. The existing `.nowrap` and `.visually-hidden`
  utilities are grandfathered; MSW-144 reconciles them with this rule.
- Do not use an ID selector. The current `#root` rule in the reset is debt.
  Add a class to the mount element when the split lands.
- Do not qualify a class with a tag in a component partial. Write `.button`,
  not `button.button`.
- Do not use `*` outside the reset, the reduced-motion rule, and the
  `.app--static` static-capture rule.

Limits:

| Limit | Value |
|---|---|
| nesting below the block | 2 levels |
| specificity | `(0,3,3)` |
| ID selectors | 0 |
| compound selectors in one rule | 3 |

- Count specificity as `(ids, classes, elements)`. `:not()` and `:is()` count
  their most specific argument. `:where()` counts zero.
- A media query does not add a nesting level or specificity.
- Use `:where()` for a base rule that a component must override.
- Do not use `!important` to win a specificity fight. Fix the selector.
- Keep `no-descending-specificity` enabled. Reorder the rules; do not disable
  the rule.

## Breakpoints

| Name | Value | Use |
|---|---|---|
| `sm` | 640 px | reflow floor; single column |
| `md` | 900 px | collapse the shell and sidebar |
| `lg` | 1100 px | compact the topbar and command trigger |
| `short` | 760 px high | vertical density |

Rules:

- Use the `media()` mixin. Do not write a raw breakpoint in a partial.
- Use `max-width` for a narrow override. Use `min-width` only for a progressive
  enhancement that the map names.
- Do not add a device breakpoint. The host is a desktop tool. The 640 px
  capture proves reflow and zoom, not a phone layout.
- The gate renders 1280x800, 1024x700, and 640x400. Check 200% zoom for the
  mission control, planner, participant table, and reveal.
- The current stylesheet also uses 720, 820, and 1180 px. These are debt. Keep
  them during the split, then consolidate in a change with screenshots.
- A container query needs a decision. Use a media query until then.
- Every animation and transition respects `prefers-reduced-motion`. The global
  reset covers the default case; test a new animation with reduced motion.

## Themes

- The dark theme is the default in `:root`. The light theme is
  `[data-theme="light"]`.
- Theme blocks live only in `_tokens.scss`. A component partial must not contain
  `[data-theme]`.
- The app sets `data-theme` from the host setting. A component must not read
  `prefers-color-scheme` directly.
- Use a semantic token. Do not branch on the theme in a component.
- A new status color has a dark and a light value. Run the contrast gate.
- Status is never color only. Add an icon, a label, or both.
- The light and dark color tokens must have the same names. The gate must fail
  when one block has a color token that the other block does not. A dated
  exemption in `scripts/token-parity.mjs` records a theme-independent token.

## `!important`

- `ai-rules/DESIGN.md` owns the rule: do not use `!important`. The current
  `design/policy.json` allows a motion exception for `animation`, `transition`,
  and `scroll-behavior`. MSW-144 resolved the mismatch in favour of the gate:
  Stylelint does not enable `declaration-no-important`, because it cannot
  exempt those three properties and the gate already checks the policy.
- Do not use `!important` for layout, color, spacing, display, visibility, or a
  component override.
- The design gate owns the current exception. Do not add a disable for any
  other use.
- The stylesheet has six uses: four in the reduced-motion block and two in
  `.app--static`. They are debt, not an approved exception.

## Gate ownership

The design gate and Stylelint check different layers. Do not duplicate a rule
with two thresholds.

| Check | Owner | Blocking |
|---|---|---|
| raw color outside a token block | design gate | yes |
| token scale for space, type, radius | design gate | locked or advisory in `design/policy.json` |
| contrast | design gate (Playwright) | yes |
| visible focus | design gate (Playwright) | yes |
| overflow, clipping, text overflow | design gate (Refract) | yes |
| `!important` policy | design gate | yes |
| reduced motion | design gate | advisory in the policy; required by this standard |
| token usage in source | Stylelint | yes |
| duplicate selectors and declarations | Stylelint | yes |
| declaration order | Stylelint | yes |
| nesting, specificity, IDs | Stylelint | yes |
| BEM class pattern | Stylelint | yes |

The gate is the rendered authority. Stylelint is the fast source check. A rule
can exist in both only when they check different layers: source and render.

The gate must compile the SCSS before the CSS pass. Use a small helper that
calls the `sass-embedded` API and writes `target/design/app.css`. Do not shell
out to a second Sass implementation. A source parser is allowed only when the
gate documents the `@each` limitation: it cannot see a generated variant.

## Stylelint

The config is `ui/stylelint.config.mjs`. It implements this contract:

- `customSyntax: "postcss-scss"` and the standard SCSS config.
- `selector-max-id: 0`.
- `selector-max-specificity: "0,3,3"`.
- `selector-max-compound-selectors: 3`.
- `max-nesting-depth: 2`.
- `selector-class-pattern` for kebab-case BEM, which also allows `u-`, `is-`,
  and `has-`.
- `no-duplicate-selectors` and
  `declaration-block-no-duplicate-properties`.
- `order/order` lists the custom properties, the declarations, the nested
  rules, and the at-rules with a block. A blockless `@include` is unspecified,
  because it emits declarations.
- `scale-unlimited/declaration-strict-value` for every colour property, and
  for margin, padding, gap, border radius, and font size. It is blocking
  (`error`). A raw value in those properties fails the gate.
- `box-shadow` is not in the strict list. The two elevation tokens own the
  elevation. A shadow that starts with `inset` is a marker or a cue, not an
  elevation.
- Allow `0`, `auto`, `none`, `transparent`, `currentColor`, `inherit`,
  `initial`, and `unset` as literal values.
- `color-no-hex` and the raw `rgb()`/`hsl()` functions are off only in
  `styles/_tokens.scss`.
- `reportNeedlessDisables`, `reportInvalidScopeDisables`, and
  `reportDescriptionlessDisables` are on in `scripts/lint-scss.mjs`.
- A `stylelint-disable` comment needs a description and an issue.

`scripts/lint-scss.mjs` runs Stylelint and compares the findings with
`ui/stylelint-baseline.json`. The baseline records the findings that existed
before the split, keyed by file, rule, and message, with a dated reason. A new
finding fails the gate. A stale entry is reported so the baseline shrinks. Run
`node scripts/lint-scss.mjs --update` only when a change removes debt and the
new baseline is reviewed. Do not enable a rule that fails on existing code
without a baseline dated in the reason.

Do not add a `declaration-no-important` rule. The gate owns `!important`, and
Stylelint cannot exempt the animation, transition, and scroll-behavior motion
window. Do not add a second selector-pattern rule with a different regex.

## Migration rule

The split must not change the visual output.

1. Add `sass-embedded`, `App.scss`, and the partials. **Done in MSW-144.**
2. Move each rule in its current order. Change no declaration, selector, or
   media query. **Done in MSW-144.**
3. Build the UI and run `scripts/design-check.sh`. The screenshot set and the
   gate findings must not change. **Done in MSW-144.**
4. Add Stylelint. Baseline the findings that predate the split; fix a finding
   that the change introduced. Keep the visual output. **Done in MSW-144.**
5. Migrate spacing in batches by view. Replace a raw value with
   `var(--space-*)`. Keep `0` as `0`. Use `calc()` for a sum of tokens.
   **Done in MSW-255.**
6. If a value is not on the locked scale, snap to the nearest token and capture
   the screenshot. A changed pixel needs a review, not a silent edit.
   **Done in MSW-255.**
7. Remove the 11 unused tokens. Do not carry them into `_tokens.scss`.
8. Make the strict token rule blocking. **Done in MSW-255.**
9. Delete `App.css`. **Done in MSW-144.**

Do not combine the split with a redesign. Do not combine a spacing batch with a
component change. A mixed diff hides a visual regression.

## Current debt

These numbers are the survey baseline. They are targets for MSW-144, not
exceptions.

| Metric | Today | Target |
|---|---|---|
| stylesheet entry | `App.scss`, `@use` only | partials under 300 lines |
| raw spacing values | 364 | 0 outside `0` |
| uses of `var(--space-*)` | 0 | every non-zero spacing value |
| unused tokens | 11 | 0 |
| width breakpoints | 6 | 3 approved |
| `!important` | 6: 4 reduced-motion, 2 static capture | 0; MSW-144 aligns the policy and the gate |
| top-level selectors | 653 | one block per file |

The 11 unused tokens are `--space-1` to `--space-8`, `--bg-deep`,
`--font-display`, and `--mint-soft`. The eight space tokens exist and nothing
uses them. That is the main reason the spacing migration matters.

## Commands

```bash
pnpm --dir ui build
pnpm --dir ui test:scss
scripts/design-check.sh
pnpm --dir ui lint:scss
node scripts/scss-duplicates.mjs   # the duplicate report; --json for a diff
node scripts/scss-tokens.mjs       # the literal census; --json for a diff
node scripts/lint-scss.mjs --update   # after a reviewed debt fix
SCSS_PARITY_UPDATE=1 pnpm --dir ui test:scss   # after an intended CSS change
```

`test:scss` compiles `App.scss` and compares a canonical form of it with
`scripts/tests/fixtures/scss-baseline.css`. The canonical form keeps the rule
order and the declaration order of each block. A selector set inside one rule
and a nested state selector do not count as a change. Regenerate the baseline
only for an intended visual change, and review the fixture diff in that commit.

`scripts/design-check.sh` is the rendered gate. Stylelint is the source gate.
Both must pass before a stylesheet change is done.

## Review checklist

- [ ] The change uses a token, not a raw value, in every token family.
- [ ] A kept literal carries `// token-exempt: <reason>`.
- [ ] The color token exists in both themes.
- [ ] The partial owns one block.
- [ ] Nesting is at most two levels below the block.
- [ ] Specificity is at most `(0,3,3)`, and the rule has no ID.
- [ ] A breakpoint comes from the approved map.
- [ ] A new variant has one source, and the TS union and the map agree.
- [ ] A placeholder has no parameter and no media query.
- [ ] The change uses no `!important`.
- [ ] The design gate and Stylelint pass.
- [ ] The split did not change a screenshot.

## Split evidence (MSW-144)

Date 2026-12-01. Base `dd1882ee` on `origin/main`. Branch `feat/scss-split2`.
The split was cut from the stylesheet on `9a5773f8` and re-run on the current
one; `ui/src/App.css` is byte-identical in both, so the source did not change.

| Check | Command | Result |
|---|---|---|
| Asset manifest | `git ls-files ui/src` | 64 partials, entry `App.scss` (63 `@use`, no rule), largest `views/_mission.scss` (253 lines), `App.css` gone |
| CSS parity | `pnpm test:scss` | pass: `App.scss` and `origin/main:ui/src/App.css` compile to the same 86,685 normalised characters |
| Design gate | `scripts/design-check.sh` | pass: 160 pages, 0 locked findings, contrast coverage 17,371/17,371 text nodes |
| Pixel diff | `scripts/pixel-diff.sh` | 8 of 635 screens differ, all in the three families below; no other screen differs |
| Stylelint | `pnpm lint:scss` | 174 baselined, 0 new, 5 advisory, 0 stale |
| Full gate | `scripts/check.sh` | pass (tracker skipped: no database in the worktree) |

The capture harness is not deterministic for three states on this machine. A
control run of one commit against itself differs on the same screens, and the
set changes each time:

- `shell-command-palette-first-run-*`: the blinking text caret in the search
  field.
- `settings-restore-busy-*`: the spinner inside the restore dialog, which
  `.app--static` does not reach.
- `plan-infeasible-dark-1024`: one pixel differs by 1/128 of a level. Two
  captures of the same commit differ by the same amount.

Control `pixel-base pixel-base` changed 3 screens; a second control changed 8;
the branch run changed 8 of 635. A deterministic static capture for the caret
and the portal spinner is follow-up work, not part of the split.

## Refactor evidence (MSW-255)

Date 2026-12-01. Branch `refactor/scss`. The refactor nests the state, modifier,
and element selectors of three families, and it adopts five shared mixins. The
stylesheet on `dcb2dc81` is the parity baseline.

| Check | Command | Result |
|---|---|---|
| CSS parity | `pnpm --dir ui test:scss` | pass for every commit: 952 canonical rules |
| Stylelint | `pnpm --dir ui lint:scss` | 158 baselined, 0 new, 5 advisory, 0 stale |
| UI tests | `pnpm --dir ui test` | 570 pass |
| Source lines | `find ui/src -name '*.scss' \| xargs wc -l` | 6618 before, 6571 after |

Duplicate rule bodies. The survey found 71 declaration blocks that two or more
rules repeat, and 229 rules in total. None of the duplicates are adjacent in
the cascade. A merge would move the second block, and the test would catch it.
The duplicate families therefore stay, and the shared declarations move into a
mixin at each site instead. That keeps every rule in place and keeps one source
for the pattern.

Cascade notes. These rules keep their original shape, because a nested form
would move them against another block in the same region:

- `.button--secondary:hover:not(:disabled)` joins `.theme-option:hover`.
- `.banner--danger svg` joins `.infeasible-panel__icon`.
- `.banner strong` joins `.activity__text strong`.
- `.privacy-line svg` joins four other icons.
- `.card > * + *` and `.card > :is(...)` sit between `.status-legend` and the
  `.matrix-card` rule.
- `.form-grid--pairs` sits at the specificity limit, and nesting the modifier
  makes the Stylelint report quote a resolved selector.

MSW-256 then made the capture deterministic: `docs/ui/capture.sh` installs a
capture stylesheet that stops the caret and every animation, including the
portal spinner that `.app--static` does not reach, and it waits for two
identical consecutive frames. Glyph anti-aliasing became stable with grayscale
text. `scripts/pixel-diff.sh HEAD HEAD` now reports 0 changed screens, and
`scripts/pixel-diff-selftest.sh` holds that control in `scripts/check.sh`.

## Refactor evidence (MSW-255, second pass)

Date 2026-12-01. Branch `refactor/scss-dry`. Base `dfdc948a`. The first pass
nested three families and added five mixins. This pass adds the measurement,
the token gate, and the dead-rule removal.

| Check | Command | Result |
|---|---|---|
| CSS parity | `pnpm --dir ui test:scss` | pass; 917 canonical rules |
| Stylelint | `pnpm --dir ui lint:scss` | 150 baselined, 0 new, 0 advisory, 0 stale |
| UI tests | `pnpm --dir ui test` | 575 pass |
| Source lines | `find ui/src -name '*.scss' \| xargs wc -l` | 6592 before, 6384 after |
| Compiled rules | `node scripts/scss-duplicates.mjs` | 955 before, 918 after |
| Token census | `node scripts/scss-tokens.mjs` | 0 literals in a token family, 8 annotated one-offs |
| Pixel diff | `scripts/pixel-diff.sh dfdc948a HEAD` | 176 of 652 screens changed, each listed below |
| Determinism control | `scripts/pixel-diff-selftest.sh HEAD` | pass: 0 of 652 changed, 29 within tolerance |

### Duplication

| Measure | Before | After |
|---|---|---|
| rules | 955 | 918 |
| exact duplicate blocks | 73 | 75 |
| redundant rules | 166 | 165 |
| near duplicate changes | 269 | 210 |
| single-declaration rules | 327 | 307 |

The block count rises because consistency turns a near duplicate into an exact
one. Two rules that used `8px` and `var(--space-2)` were a near duplicate; they
are now one duplicate block. Thirteen such pairs became exact. The near
duplicate count falls by 59 for the same reason.

`scripts/scss-duplicates.mjs` gives every block a cascade verdict. Eight of the
75 can merge at the first user, and the rest cannot: a rule between the two
occurrences sets the same property family. Merging one of those would move a
declaration across that rule, which changes the result. The tool prints the
blocking selector, so the next pass can merge the eight without a judgement
call.

### Tokens

| Family | Literals before | Literals after |
|---|---|---|
| colour | 0 | 0 |
| space | 360 declarations | 0 |
| radius | 3 (`999px`, `50%`) | 0 |
| type size | 0 | 0 |

Eight values stay off the scale with a reason on the line:

| Value | Rule | Reason |
|---|---|---|
| `40px` | `.people-table td:first-child` at 640 | clearance for the row menu |
| `20px` | `.lock-holes` | list indent is a text measure |
| `112px` | `.setup-view` | scroll clearance for the fixed footer |
| 5 inset shadows | marker and cue rings, not elevation | not elevation |

Stylelint blocks a raw value in those families. The proof:

```text
components/_toggle.scss:24 scale-unlimited/declaration-strict-value
  Expected variable, function or keyword for "7px" of "padding"
components/_toggle.scss:25 scale-unlimited/declaration-strict-value
  Expected variable, function or keyword for "#123456" of "color"
```

A bare `// token-exempt:` keeps the finding. A marker with a reason drops it,
and `scripts/scss-tokens.mjs` counts the marker.

### Deliberate visual changes

| Screen | Change | Why |
|---|---|---|
| dialogs with a list | `padding-left` 18 → 16 px | on the space scale |
| setup readiness | icon `margin-top` 2 → 4 px | on the space scale |
| people actions | row error `margin-top` 6 → 8 px | on the space scale |
| summary and handover labels | tracking 0.04 and 0.05 → 0.06 em | one role, one value |
| backup and restore headings | weight 650 → 600 | one heading weight |
| people, settings summaries | 3 first-column paddings 0.5 px apart | one rule |
| restore radio | `border-radius` 50% → token | same circle |

A spacing change moves text by at most 2 px, which the 8 px tolerance absorbs.
The tracking change moves a label by 0.24 px per glyph. On
`people-leave-dialog` one label wraps, so the list below it moves by 2 px. That
screen shows the largest count, 10,557 pixels (12,374 with the fill-in list).
A capture of that screen with only the tracking change reverted is
byte-identical to the branch capture, so the tracking owns those pixels.

No other family moved a screen. The three merged rules and the deletions keep
their screens identical: `mission-first-run*`, `people-populated*`, `plan-*`,
and `matrix-*` do not appear in the changed list.

### Placeholders

There is no placeholder and no `@extend`. See "Placeholders for shared blocks"
above for the measurement.

## Token families for tracking, weight, border width, and stacking

The client asked for the four families that the first pass left unscaled.

| Family | Scale | Steps in use | Literals before | After |
|---|---|---|---|---|
| tracking | `--tracking-normal/wide/eyebrow` | 0, 0.04em, 0.06em | 4 values, 8 uses | 0 |
| weight | `--weight-regular/medium/semibold/bold/black` | 400, 500, 600, 800, 900 | 5 values, 63 uses | 0 |
| border width | `--border-hairline/thin/strong` | 1px, 2px, 3px | 4 values, 106 uses | 0 |
| stacking | `--z-raised/dropdown/modal/top` | 10, 20, 40, 60 | 7 values, 9 uses | 0 |

The census reads all four families. It reports `0` literals in a token family
and 14 annotated one-offs in total (8 from the first pass, 6 new).

### Collapsed values

| Value | Step | Reason |
|---|---|---|
| `letter-spacing: 0.01em` | `--tracking-normal` (0) | 0.12px per glyph on one heading |
| `letter-spacing: 0.02em` | `--tracking-normal` (0) | 0.24px per glyph on one label |
| `border: 4px` in forced-colors | `--border-strong` (3px) | 1px thinner ring, high-contrast mode only |

### Stacking

| Rule | Before | After | Reason |
|---|---|---|---|
| `.row-menu__panel` | 100 | `--z-dropdown` (20) | a dropdown must stay under a modal |
| `.dialog-backdrop` | 80 | `--z-modal` (40) | one name for the modal layer |
| `.popover` | 30 | `--z-dropdown` (20) | one name for a dropdown |
| `.skip-link` | 100 | `--z-top` (60) | above every layer, one step |
| table head, wizard | 2 | `--z-raised` (10) | one name for in-page raise |

Three values stay literal: the matrix corner, head, and body column at 4, 3,
and 1. They are local counters in one stacking context. The ladder would put
two of them on the same plane and the corner would fall behind the head. Each
carries `// token-exempt: one local counter inside the matrix`.

### What the gate does not cover

| Property | Values | Reason |
|---|---|---|
| dimensions | 61 | a control height, an icon box, a column width: geometry, not a scale |
| grid tracks | 22 | a layout measure that follows the view |
| outline and offset | 5 | the focus ring, one pattern in `focus-ring()` |
| position | 13 | a placement, not a rhythm |
| motion, transform, mask, scroll margin | 10 | a one-off effect |
| flex | 4 | a grow or shrink factor, not a length |
| text underline offset | 1 | a link underline, one pattern |

### Gate proof

```text
components/_toggle.scss:24 scale-unlimited/declaration-strict-value
  Expected variable, function or keyword for "0.037em" of "letter-spacing"
components/_toggle.scss:25 ... for "650" of "font-weight"
components/_toggle.scss:26 ... for "3px" of "border-width"
components/_toggle.scss:27 ... for "5000" of "z-index"
```

Each reverted on its own; the gate returned to 0 new.

### Deliberate visual changes

The value-level diff of the compiled CSS holds nine changed declarations and
nothing else. Two of them paint. The other seven are a layer or a width that no
captured state shows:

| Screen family | Change | Screens | Pixels |
|---|---|---|---|
| mission, command palette | round label tracking 0.02em -> 0 | 39 | 16 to 1124 |
| settings | backup history heading tracking 0.01em -> 0 | 84 | up to 1124 |

123 of 652 screens changed, 16 to 1124 pixels, mean 509. Each is one of these
two declarations. A capture of `mission-populated-dark-1280` and of
`settings-backups-populated-dark-1280` with only those two declarations
reverted is byte-identical to the merge base, so the tracking owns every
changed pixel.

The layer changes moved nothing: no captured state shows a dropdown, a modal,
and a raised table head at once. The forced-colors ring at 4px is not in the
capture matrix. The border and weight tokens carry their old values.

### Declaration order

A second Stylelint pass moved 125 declarations into the order in this document.
The compiled stylesheet keeps 798 rules with the same selector set and the same
declarations per rule. Two rules swap `flex` and `flex-direction`, which are
independent properties, so no shorthand and longhand pair changes result.

The pixel diff against the same merge base before and after the reorder reports
the same 123 screens, so the reorder moved no pixel. The Stylelint baseline
falls from 139 entries to 14. The 14 that remain are selector structure:
compound count, specificity, duplicate selectors, and one ID. Each needs a
markup or selector change, not a reorder.
