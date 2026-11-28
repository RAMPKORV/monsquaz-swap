# ADR 0009 — Reform the design system

Date: 2026-11-28

## Status

Accepted. Tracker decisions D-046, D-047, and D-048. Issues MSW-099, MSW-100,
and MSW-102. This ADR supersedes ADR 0006.

## Context

The host UI used a type scale with seven steps below 12 pixels. The app had
109 font-size declarations below 12 pixels. Meta text was hard to read at
1024×700. The scales in ADR 0006 also had near-duplicate steps (10, 10.5, 11,
and 11.5 pixels; 2 and 6 pixels of spacing; 6, 12, and 16 pixels of radius).

The look was a neutral admin template with a blue accent. It did not carry the
Monsquaz identity. The design gate checked overflow, contrast, and focus. It
did not check text size, button hierarchy, copy, target size, or status
coding.

## Decisions

### D-046: a restrained tracker-retro identity

1. **Brand colors come from the old Monsquaz site.** Spring green `#00ff80`,
   arrow green `#1de376`, hot pink `#ff007f`, and retro silver `#c0c0c0`.
2. **Green is the action color.** The primary button is `#1de376` with dark
   ink `#001109` in both themes. Links and selected states use
   `--action-text`.
3. **Pink is for the brand only.** `--brand-pink` and `--brand-pink-text`
   appear only in `.brand` and `.reveal` rules.
4. **The band is the one decorative element.** A 3 pixel stripe with seven
   hard-stop greens sits under the top bar. It does not move.
5. **Neutrals have a green tint.** Dark is the default theme. Light is a peer
   theme with the same hue roles.
6. **No animation gimmicks, no mascot, and no photo imagery** from the old
   site.
7. **The mark is an inline SVG.** A pink down-arrow and a green up-arrow, each
   with one darker facet, sit side by side with a vertical offset. The
   wordmark `MONSQUAZ SWAP` uses Archivo at 125% width and weight 900.

### D-047: new scales

These scales replace the scales in ADR 0006.

| Scale | Values |
|---|---|
| Type (px) | 12, 13, 14, 16, 20, 24, 32, 44 |
| Spacing (px) | 0, 4, 8, 12, 16, 24, 32, 48, 64 |
| Radius (px) | 0, 4, 8, 999 |
| Shadow | `--shadow-popover`, `--shadow-dialog` |

1. **Nothing is smaller than 12 pixels.** This is a locked rule.
2. **Body text is 14 pixels** with line-height 1.5. Headings use line-height
   1.25.
3. **Weights are 400, 600, and 800.** Weight 900 is for the wordmark only.
4. **Type tokens.**
   - `--text-xs` 12: meta and eyebrows. Eyebrows are uppercase, 600, with
     0.06em letter spacing.
   - `--text-sm` 13: secondary table text.
   - `--text-md` 14: body.
   - `--text-lg` 16: section titles and lead text.
   - `--text-xl` 20: card and dialog titles.
   - `--text-2xl` 24: page titles. Archivo at 112% width, weight 800.
   - `--text-3xl` 32: key numbers.
   - `--text-4xl` 44: the reveal display.
5. **Fonts are bundled.** Archivo (variable, with a width axis) is the body
   face. IBM Plex Mono 500 is for track codes, round labels such as R03, times
   in tables, and pattern rows. Aligned numbers use tabular figures.
6. **Radius roles.** 4 pixels for controls and chips. 8 pixels for cards,
   dialogs, and popovers. 999 pixels for pills and dots.
7. **Components.** The primary button is 36 pixels tall with 16 pixels of
   padding. The secondary button has a 1 pixel `--line-strong` border. The
   quiet button is text only, with a target of at least 24×24 pixels. The
   danger button is an outline. The focus ring is 2 pixels of `--focus` with
   a 2 pixel offset. A card is `--surface` with a 1 pixel `--line` border and
   an 8 pixel radius. Cards do not nest more than two levels.

### D-048: new locked gate rules

| Rule | Check |
|---|---|
| `type-floor` | No rendered text node is smaller than 12 pixels. |
| `one-primary` | One visible primary button per page outside dialogs, and one per open dialog. |
| `copy-hygiene` | No snake_case outside `code` and `kbd`, no placeholder handles, no lorem, no `Item 1`, and no `should`, `etc.`, `e.g.`, `i.e.`, or `and/or`. |
| `single-date-formatter` | Only `ui/src/format.ts` calls `toLocale*String` or `Intl.DateTimeFormat`. |
| `target-size` | Every visible interactive element is at least 24×24 pixels. Inline text links in a sentence are exempt. |
| `status-triple` | Every `.status-chip` has an icon and text. |
| `pink-scope` | The brand pink tokens appear only in `.brand` and `.reveal` rules. |

## Consequences

- `ui/src/App.css` uses the new tokens. No declaration is below 12 pixels.
- The shell has a brand top bar, the band, a lifecycle nav, and one status
  chip. The bottom status bar is gone. The version is in the help menu.
- Dates and times go through `formatInstant`, `formatRelative`, and
  `formatDate`. The zone shows once, not after every time.
- `design/policy.json` holds the new scales and rules. `design/baseline.json`
  has no entries.
- A scale or rule change still needs a tracker decision or an ADR, a policy
  diff, a baseline diff, and a gate run.

## Evidence

- `scripts/design-check.sh` passes with 0 locked findings.
- `node --test scripts/design-rules.test.mjs` passes.
- Screenshots for the phase 1 review are in the MSW-099 tracker evidence.
