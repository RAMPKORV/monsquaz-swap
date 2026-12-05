import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  adornmentVerdicts,
  blockRhythmVerdicts,
  contrastRatio,
  contrastWithOpacity,
  copyViolations,
  dateFormatterViolations,
  meetsTargetSize,
  overlayVerdicts,
  pinkScopeViolations,
  rightInsetFromPosition,
  shellViolations,
  rhythmVerdicts,
  subjectClasses,
  tsxClassNames,
} from "./design-rules.mjs";

const color = (hex) => ({
  r: Number.parseInt(hex.slice(1, 3), 16),
  g: Number.parseInt(hex.slice(3, 5), 16),
  b: Number.parseInt(hex.slice(5, 7), 16),
  a: 1,
});

// The real tokens, so a fixture cannot drift away from the stylesheet.
// The split keeps one token source: ui/src/styles/_tokens.scss.
const tokens = (() => {
  const css = readFileSync(
    new URL("../ui/src/styles/_tokens.scss", import.meta.url),
    "utf8",
  );
  const read = (pattern) => {
    const block = css.match(new RegExp(`(?:${pattern})\\s*\\{([^}]*)\\}`));
    assert.ok(block, `_tokens.scss has no ${pattern} block`);
    return Object.fromEntries(
      [...block[1].matchAll(/(--[a-z0-9-]+)\s*:\s*([^;]+);/g)].map(
        ([, name, value]) => [name, value.trim()],
      ),
    );
  };
  return {
    dark: read(":root"),
    light: read(String.raw`\[data-theme="light"\]`),
  };
})();

const token = (theme, name) => tokens[theme][name] ?? tokens.dark[name];

test("copy hygiene flags identifiers, placeholders, and banned words", () => {
  assert.deepEqual(copyViolations("Set max_handoffs to 4"), ["snake-case"]);
  assert.deepEqual(copyViolations("Held by user-02"), ["placeholder-handle"]);
  assert.deepEqual(copyViolations("Lorem ipsum"), ["lorem"]);
  assert.deepEqual(copyViolations("Item 1"), ["item-n"]);
  assert.deepEqual(copyViolations("You should claim"), ["should"]);
  assert.deepEqual(copyViolations("Tracks, files, etc."), ["etc"]);
  assert.deepEqual(copyViolations("A pack, e.g. drums"), ["eg"]);
  assert.deepEqual(copyViolations("The host, i.e. you"), ["ie"]);
  assert.deepEqual(copyViolations("Seeds and/or edits"), ["and-or"]);
});

test("copy hygiene passes clean product copy", () => {
  assert.deepEqual(
    copyViolations("Choose how many exchange tracks you will edit (1 to 20)."),
    [],
  );
  assert.deepEqual(copyViolations("noor.wav claimed S7F3A in R03"), []);
  assert.deepEqual(copyViolations("Night Shift Vol. 2"), []);
});

test("date formatting calls are found", () => {
  const source = [
    "const a = date.toLocaleString();",
    "const b = new Intl.DateTimeFormat('en', {});",
    "const c = Intl.DateTimeFormat().resolvedOptions();",
    "const d = date.toLocaleDateString('en');",
    "const e = date.toLocaleTimeString();",
    "const f = new Intl.PluralRules('en');",
    "const g = new Date(value).getTime();",
    "const h = Date.parse(value);",
    "const i = new Date();",
  ].join("\n");
  assert.deepEqual(
    dateFormatterViolations(source).map((item) => item.line),
    [1, 2, 3, 4, 5, 7, 8],
  );
});

test("brand pink stays inside brand and reveal rules", () => {
  const css = `
:root { --brand-pink: #ff007f; }
[data-theme="light"] { --brand-pink-text: #c80064; }
.brand__mark-down { fill: var(--brand-pink); }
.reveal-header h1 { color: var(--brand-pink-text); }
@media (max-width: 900px) {
  .reveal-credits li { border-color: var(--brand-pink); }
}
.button--primary { background: var(--brand-pink); }
.brand, .nav-item { color: var(--brand-pink-text); }
`;
  assert.deepEqual(
    pinkScopeViolations(css).map((item) => item.selector),
    [".button--primary", ".brand, .nav-item"],
  );
});

test("target size needs 24 by 24 pixels", () => {
  assert.equal(meetsTargetSize(24, 24), true);
  assert.equal(meetsTargetSize(23.6, 32), true);
  assert.equal(meetsTargetSize(20, 32), false);
  assert.equal(meetsTargetSize(32, 18), false);
});

test("a text token at 0.6 opacity fails on its surface, and passes at 1.0", () => {
  // Known-bad fixtures from the stylesheet. The old probe read the raw token
  // pair and reported a pass for the 0.6 cases (MSW-136).
  for (const theme of ["dark", "light"]) {
    const page = color(token(theme, "--bg"));
    const label = color(token(theme, "--muted"));
    const surface = color(token(theme, "--surface-3"));
    assert.ok(
      contrastWithOpacity(label, surface, page, 1) >= 4.5,
      `${theme} muted label on surface-3 at full opacity`,
    );
    assert.ok(
      contrastWithOpacity(label, surface, page, 0.6) < 4.5,
      `${theme} muted label on surface-3 at 0.6 opacity must fail`,
    );
    assert.ok(
      contrastRatio(label, surface) >= 4.5,
      `${theme} raw tokens alone would pass, which is the blind spot`,
    );
  }

  // The disabled danger fill: 5.18:1 raw, 1.89:1 at 0.6 over the light page.
  for (const theme of ["dark", "light"]) {
    const page = color(token(theme, "--bg"));
    const ink = color(token(theme, "--danger-ink"));
    const fill = color(token(theme, "--danger-fill"));
    assert.ok(contrastWithOpacity(ink, fill, page, 1) >= 4.5, `${theme} danger ink`);
    assert.ok(
      contrastWithOpacity(ink, fill, page, 0.6) < 4.5,
      `${theme} danger ink at 0.6 opacity must fail`,
    );
  }
});


test("unstyled-class counts only the subject compound as styled", () => {
  const styled = subjectClasses(`
    .error-code code { color: red; }
    .bot-mapping > .field:first-child { grid-column: 1 / -1; }
    .chip:hover, .card > :is(.header-actions, .join-actions) { margin: 0; }
    :is(.lede, .eyebrow) { color: red; }
    .row:not(.row--quiet) { padding: 0; }
    @media (max-width: 640px) { .wide { display: none; } }
    /* .ghost { color: red; } */
  `);
  assert.ok(styled.has("chip"), "a subject with a pseudo-class counts");
  assert.ok(styled.has("row") && styled.has("wide"));
  assert.ok(!styled.has("error-code"), "an ancestor-only class is not styled");
  assert.ok(!styled.has("field"), "a contextual rule is not a base rule");
  assert.ok(!styled.has("header-actions"), "a contextual :is() is not a base rule");
  assert.ok(!styled.has("bot-mapping"));
  assert.ok(!styled.has("row--quiet"), ":not() does not style a class");
  assert.ok(!styled.has("ghost"), "comments do not count");
  assert.ok(styled.has("lede") && styled.has("eyebrow"), "a bare :is() list counts");
});

test("tsx class names skip template holes and modifier stems", () => {
  const names = tsxClassNames(
    'className="field error-code" x className={`role role--${kind} ${extra}`}',
  ).map(({ name }) => name);
  assert.deepEqual(names, ["field", "error-code", "role"]);
});

const rhythmRule = {
  pairMinPx: 2,
  groupMinPx: 12,
  dividerSideMinPx: 12,
  proseMinPx: 8,
  denseMinPx: 4,
  proximityRatio: 2,
};

const pairRecord = (overrides) => ({
  aControl: false,
  bControl: false,
  aTitle: false,
  bTitle: false,
  dense: false,
  prose: false,
  dividerUp: null,
  dividerDown: null,
  ...overrides,
});

// A label, its help, the next label, and its help. Atoms 0 to 3 stack down.
function stack({ labelToHelp, helpToNext, divider = null }) {
  return [
    pairRecord({ a: 0, b: 1, gap: labelToHelp, aTitle: true }),
    pairRecord({
      a: 1,
      b: 2,
      gap: helpToNext,
      bTitle: true,
      dividerUp: divider?.[0] ?? null,
      dividerDown: divider?.[1] ?? null,
    }),
    pairRecord({ a: 2, b: 3, gap: labelToHelp, aTitle: true }),
  ];
}

test("text-rhythm fails a cramped label, help, and next-label stack", () => {
  // The lost .field rule: help touches its label, and the next label sits
  // as close as the help.
  const lost = rhythmVerdicts(stack({ labelToHelp: 0.8, helpToNext: 4 }), rhythmRule);
  assert.deepEqual(lost.map((failure) => failure.kind), ["pair", "group", "pair"]);
  // 8 px setting rows: 4 px label to help, 8 px on each side of the divider.
  const rows = rhythmVerdicts(stack({ labelToHelp: 4, helpToNext: 17, divider: [8, 8] }), rhythmRule);
  assert.deepEqual(rows.map((failure) => failure.kind), ["divider"]);
  // An equidistant label: 12 px above it and 8 px below it.
  const equidistant = rhythmVerdicts(stack({ labelToHelp: 8, helpToNext: 12 }), rhythmRule);
  assert.deepEqual(equidistant.map((failure) => failure.kind), ["proximity"]);
});

test("text-rhythm passes the fixed rhythm", () => {
  assert.deepEqual(rhythmVerdicts(stack({ labelToHelp: 4, helpToNext: 12 }), rhythmRule), []);
  assert.deepEqual(
    rhythmVerdicts(stack({ labelToHelp: 4, helpToNext: 25, divider: [12, 12] }), rhythmRule),
    [],
  );
});

test("text-rhythm keeps heading groups tight and relaxes dense lists", () => {
  // Eyebrow to title to subtitle is one group: 4 px is right.
  const heading = rhythmVerdicts(
    [
      pairRecord({ a: 0, b: 1, gap: 4, aTitle: true, bTitle: true }),
      pairRecord({ a: 1, b: 2, gap: 4, aTitle: true }),
    ],
    rhythmRule,
  );
  assert.deepEqual(heading, []);
  const dense = rhythmVerdicts([pairRecord({ a: 0, b: 1, gap: 4, bTitle: true, dense: true })], rhythmRule);
  assert.deepEqual(dense, []);
  const prose = rhythmVerdicts([pairRecord({ a: 0, b: 1, gap: 4, prose: true })], rhythmRule);
  assert.deepEqual(prose.map((failure) => failure.kind), ["prose"]);
});
// MSW-287: the read-only banner sat flush against the page heading, and the
// text-rhythm rule could not see between blocks.
const blockRule = {
  scale: [0, 4, 8, 12, 16, 24, 32, 48, 64],
  standardStepPx: 16,
  tolerancePx: 0.5,
};

const blockRecord = (overrides) => ({
  kind: "gap",
  container: "div.view",
  a: "section.card",
  b: "section.card",
  gap: 12,
  ...overrides,
});

test("block-rhythm fails an off-scale gap and a banner flush against a heading", () => {
  const failures = blockRhythmVerdicts(
    [
      blockRecord({ gap: 10 }),
      blockRecord({ kind: "banner", a: "section.banner", b: "h1", gap: 0 }),
    ],
    blockRule,
  );
  assert.deepEqual(
    failures.map((failure) => failure.kind),
    ["gap", "banner"],
  );
  assert.match(failures[0].reason, /10 is not a rhythm step/);
  assert.match(failures[1].reason, /banner to heading gap 0 < 16/);
});

test("block-rhythm fails a section heading flush against the block above it", () => {
  const failures = blockRhythmVerdicts(
    [blockRecord({ gap: 0, bHeading: true })],
    blockRule,
  );
  assert.deepEqual(failures.map((failure) => failure.kind), ["heading"]);
  assert.match(failures[0].reason, /heading gap 0 < 16/);
});

test("block-rhythm accepts a rhythm step and a banner with the standard step", () => {
  assert.deepEqual(
    blockRhythmVerdicts(
      [
        blockRecord({ gap: 12 }),
        blockRecord({ gap: 16 }),
        blockRecord({ kind: "banner", gap: 16 }),
      ],
      blockRule,
    ),
    [],
  );
});

test("block-rhythm tolerates sub-pixel layout", () => {
  assert.deepEqual(blockRhythmVerdicts([blockRecord({ gap: 11.8 })], blockRule), []);
});

test("trailing-adornment reads a right-anchored background position", () => {
  assert.equal(rightInsetFromPosition("calc(100% - 8px)"), 8);
  assert.equal(rightInsetFromPosition("100%"), 0);
  assert.equal(rightInsetFromPosition("50%"), null);
  assert.equal(rightInsetFromPosition("calc(50% + 2px)"), null);
});

test("trailing-adornment fails a 4px right inset against an 8px text inset", () => {
  const rule = { tolerancePx: 1 };
  const tight = adornmentVerdicts(
    [{ field: "select.input", kind: "background", textInset: 8, inset: 4 }],
    rule,
  );
  assert.equal(tight.length, 1);
  assert.match(tight[0].reason, /trailing inset 4 != text inset 8/);
  assert.deepEqual(
    adornmentVerdicts(
      [{ field: "select.input", kind: "background", textInset: 8, inset: 9 }],
      rule,
    ),
    [],
  );
  const native = adornmentVerdicts(
    [{ field: "select.input", kind: "native", textInset: 8, inset: null }],
    rule,
  );
  assert.equal(native.length, 1);
  assert.match(native[0].reason, /native chevron/);
});

// MSW-178: the sidebar scrolled with the content, so the top menu left the
// viewport. The snapshot is from the broken build at 1280x800 on Settings.
test("the shell rule fails when the page scrolls the sidebar out", () => {
  const rect = (left, top, right, bottom) => ({ left, top, right, bottom });
  const firstAtTop = rect(8, 67, 223, 103);
  const lastAtTop = rect(8, 748, 223, 784);
  const firstScrolled = rect(8, -493, 223, -457);
  const lastScrolled = rect(8, 188, 223, 224);
  const bar = rect(0, 0, 1280, 48);
  const band = rect(0, 48, 1280, 51);
  const problems = shellViolations({
    viewport: { width: 1280, height: 800 },
    atTop: {
      first: firstAtTop,
      last: lastAtTop,
      topbar: bar,
      band,
      sidebarScrollTop: 0,
      contentScrollTop: 0,
    },
    atBottom: {
      first: firstScrolled,
      last: lastScrolled,
      topbar: rect(0, -560, 1280, -512),
      band: rect(0, -512, 1280, -509),
      sidebarScrollTop: 0,
      contentScrollTop: 1121,
    },
    pageScroll: 560,
  });
  assert.ok(problems.some((problem) => problem.includes("the page scrolled")));
  assert.ok(problems.some((problem) => problem.includes("first sidebar item")));
});

test("the shell rule passes when only the content scrolls", () => {
  const rect = (left, top, right, bottom) => ({ left, top, right, bottom });
  const state = {
    first: rect(8, 67, 223, 103),
    last: rect(8, 748, 223, 784),
    topbar: rect(0, 0, 1280, 48),
    band: rect(0, 48, 1280, 51),
    sidebarScrollTop: 0,
    contentScrollTop: 1121,
  };
  assert.deepEqual(
    shellViolations({
      viewport: { width: 1280, height: 800 },
      atTop: state,
      atBottom: state,
      pageScroll: 0,
    }),
    [],
  );
});


// A fixed-overlay pair: one overlay box and one text or control box.
const overlayRule = { minOverlapPx: 2 };
const overlay = (rect) => ({ describe: "div.foot", position: "sticky", rect });
const pageAt = (atoms, overlays, scrollportBottom = 360) => ({
  overlays,
  atoms,
  scrollportBottom,
});
const atom = (rect, control = false, overlay = -1) => ({
  describe: control ? "button.continue" : "p.help",
  text: "Last help line.",
  control,
  overlay,
  rects: [rect],
});

test("fixed-overlay flags an overlay that covers text at the scroll end", () => {
  // The footer sits over the last help line and the Continue button.
  const foot = overlay({ top: 300, bottom: 360, left: 0, right: 640 });
  const hits = overlayVerdicts(
    pageAt(
      [
        atom({ top: 348, bottom: 364, left: 16, right: 624 }),
        atom({ top: 310, bottom: 350, left: 520, right: 624 }, true),
      ],
      [foot],
    ),
    overlayRule,
  );
  assert.equal(hits.length, 2);
  assert.equal(hits[1].atom.control, true);
});

test("fixed-overlay passes a footer that reserves its height", () => {
  const foot = overlay({ top: 300, bottom: 360, left: 0, right: 640 });
  // The last help line ends above the footer's top edge.
  assert.deepEqual(
    overlayVerdicts(
      pageAt([atom({ top: 280, bottom: 298, left: 16, right: 624 })], [foot]),
      overlayRule,
    ),
    [],
  );
});

test("the shell rule catches a sidebar that scrolls as a whole", () => {
  const rect = (left, top, right, bottom) => ({ left, top, right, bottom });
  const state = {
    first: rect(8, 67, 223, 103),
    last: rect(8, 748, 223, 784),
    topbar: rect(0, 0, 1280, 48),
    band: rect(0, 48, 1280, 51),
    sidebarScrollTop: 0,
    contentScrollTop: 0,
  };
  const problems = shellViolations({
    viewport: { width: 1280, height: 800 },
    atTop: state,
    atBottom: { ...state, sidebarScrollTop: 120 },
    pageScroll: 0,
  });
  assert.ok(problems.some((problem) => problem.includes("sidebar scrolled as a whole")));
});

test("fixed-overlay needs a real overlap, not a touching edge", () => {
  const foot = overlay({ top: 300, bottom: 360, left: 0, right: 640 });
  assert.deepEqual(
    overlayVerdicts(
      pageAt([atom({ top: 298, bottom: 300, left: 16, right: 624 })], [foot]),
      overlayRule,
    ),
    [],
  );
  // Side by side: the boxes share no column.
  assert.deepEqual(
    overlayVerdicts(
      pageAt([atom({ top: 320, bottom: 340, left: 700, right: 900 })], [foot]),
      overlayRule,
    ),
    [],
  );
});

test("fixed-overlay ignores a header that pins to the top edge", () => {
  // A sticky table header covers a row at the end of the scroll, but the row
  // scrolls into reach, so it is not a hit.
  const header = { describe: "th", position: "sticky", rect: { top: 0, bottom: 40, left: 0, right: 640 } };
  assert.deepEqual(
    overlayVerdicts(pageAt([atom({ top: 10, bottom: 30, left: 16, right: 240 })], [header], 400), overlayRule),
    [],
  );
});

test("fixed-overlay still catches a toast over a footer's own button", () => {
  // The Continue button lives in the footer overlay; a second overlay (the
  // toast) covers it, so the pair is a hit.
  const foot = overlay({ top: 300, bottom: 360, left: 0, right: 640 });
  const toast = { describe: "div.toast", position: "fixed", rect: { top: 320, bottom: 356, left: 480, right: 720 } };
  const hits = overlayVerdicts(
    pageAt([atom({ top: 310, bottom: 350, left: 520, right: 624 }, true, 0)], [foot, toast]),
    overlayRule,
  );
  assert.equal(hits.length, 1);
  assert.equal(hits[0].overlay.describe, "div.toast");
});
