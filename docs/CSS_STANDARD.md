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

## File layout

```text
ui/src/
  App.tsx
  App.scss                     entry point; @use only
  styles/
    _tokens.scss               :root and [data-theme="light"] only
    _breakpoints.scss          SCSS map; no CSS output
    _mixins.scss               focus, control, stack, media
    _placeholders.scss         %visually-hidden, %truncate
    base/
      _reset.scss
      _typography.scss
    shell/
      _app.scss
      _sidebar.scss
      _topbar.scss
      _statusbar.scss
    components/
      _button.scss
      _dialog.scss
      _table.scss
      _badge.scss
    views/
      _mission.scss
      _setup.scss
      _setup-wizard.scss
      _setup-advanced.scss
      _people.scss
      _people-actions.scss
      _plan.scss
      _planner.scss
      _queue.scss
      _rounds.scss
      _reveal.scss
      _reveal-credits.scss
      _join.scss
      _audit.scss
      _settings.scss
      _settings-backup.scss
      _restore.scss
      _bot-setup.scss
      _bot-pairing.scss
    utilities/
      _utilities.scss
      _responsive-1320.scss
      _responsive-1180.scss
      _responsive-1100.scss
      _responsive-900.scss
      _responsive-820.scss
      _responsive-720.scss
      _responsive-640.scss
```

The split added these folders and files to the first layout:

- `base/_fonts.scss` holds the three `@font-face` rules.
- `components/` also holds `_page-header`, `_status-chip`, `_state-panel`,
  `_toggle`, `_filter`, `_dialog`, `_picker`, `_dialog-footer`, `_toast`,
  `_palette`, `_graph`, `_layout`, `_zoned`, and `_handover`.
- `views/` also holds the planner, queue, rounds, join, restore, and bot setup
  partials above.
- `utilities/_responsive-*.scss` holds the seven responsive override blocks.
  A media query block stays whole: splitting it across partials would reorder
  its rules against the other media blocks.

Rules:

- `App.scss` is the only entry point. It uses the partials in cascade order:
  tokens, base, shell, components, views, utilities.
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
- `ui/src/App.css` is removed. Do not add a second entry stylesheet.

## Tokens

Tokens are CSS custom properties. They are not SCSS variables.

- One token source exists: `styles/_tokens.scss`. It holds the `:root` and
  `[data-theme="light"]` blocks.
- Do not define a token in a component partial. Do not add a second runtime
  token source.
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

## Mixins and placeholders

Use a mixin when the pattern takes a parameter or appears inside a media query.
Use a placeholder only when the pattern has no parameter and no media query.

| Name | Kind | Purpose |
|---|---|---|
| `focus-ring($offset)` | mixin | the one visible focus style |
| `control($height)` | mixin | shared button and field box |
| `stack($gap)` | mixin | vertical flex with a token gap |
| `cluster($gap)` | mixin | horizontal flex with a token gap |
| `media($name)` | mixin | one approved breakpoint |
| `%visually-hidden` | placeholder | screen-reader-only text |
| `%truncate` | placeholder | one-line ellipsis |
| `%reset-list` | placeholder | list reset |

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
- `@extend` is allowed only for a placeholder. Do not extend a concrete
  selector.
- `@extend` cannot cross a media query. Use a mixin for a responsive pattern.
- A placeholder name starts with `%`. A class name starts with `.`.
- Do not create a mixin for one declaration. Use the declaration.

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
  when one block has a color token that the other block does not.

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
- `order/order` and `order/properties-order`: custom properties first, then
  declarations, then nested rules and at-rules.
- `scale-unlimited/declaration-strict-value` for color, background, fill,
  stroke, and shadow. It is advisory (`warning`) during the spacing batches.
  Padding, margin, gap, font size, and radius join it when the batches land.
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
new baseline is reviewed.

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
6. If a value is not on the locked scale, snap to the nearest token and capture
   the screenshot. A changed pixel needs a review, not a silent edit.
7. Remove the 11 unused tokens. Do not carry them into `_tokens.scss`.
8. Make the strict token rule blocking.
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
scripts/design-check.sh
pnpm --dir ui lint:scss
node scripts/lint-scss.mjs --update   # after a reviewed debt fix
```

`scripts/design-check.sh` is the rendered gate. Stylelint is the source gate.
Both must pass before a stylesheet change is done.

## Review checklist

- [ ] The change uses a token, not a raw value.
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

Date 2026-11-30. Base `11f61dfc` on `origin/main`, branch `feat/scss-split`.

| Check | Command | Result |
|---|---|---|
| Asset manifest | `git ls-files ui/src` | 53 partials, entry `App.scss` (60 lines, `@use` only), largest `views/_reveal.scss` (290 lines), `App.css` gone |
| CSS parity | `pnpm test:scss` | pass: `App.scss` and the base `App.css` compile to the same 84,932 normalized characters |
| Layout | `scripts/design-check.sh` | pass: 143 pages, 0 locked findings, contrast 15,024/15,024 text nodes |
| Pixel diff | `scripts/pixel-diff.sh origin/main HEAD` | 604 of 610 screenshots identical; see the flake note |
| Stylelint | `pnpm lint:scss` | 170 baselined, 0 new, 5 advisory, 0 stale |

The split introduced no Stylelint finding. Its only fix was the `@use`
spelling: Sass resolves `base/fonts` to `base/_fonts.scss`, and the standard
config rejects a leading underscore in the request.

The pixel diff is not deterministic for two animated states on a loaded
machine. Run 1 reported 11 changed screenshots, run 2 reported 6, and
`scripts/pixel-diff.sh origin/main origin/main` reported 9. The screens are
`shell-command-palette-first-run-*` (the blinking text caret in the search
field), `settings-restore-busy-*` (the spinner inside a portal dialog, which
`.app--static` does not reach), and one 0.0078-pixel difference in
`plan-infeasible-dark-1024`. Two captures of the same commit differ by the
same pixel counts. No changed screen is caused by the split: the emitted CSS
is identical. A deterministic static capture for the text caret and portal
animations needs its own change; until then, read a non-zero pixel diff
against these screen families.
