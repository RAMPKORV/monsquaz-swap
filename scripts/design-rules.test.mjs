import { test } from "node:test";
import assert from "node:assert/strict";
import {
  contrastRatio,
  contrastWithOpacity,
  copyViolations,
  dateFormatterViolations,
  isRetryableRenderError,
  meetsTargetSize,
  pinkScopeViolations,
} from "./design-rules.mjs";

const color = (hex) => ({
  r: Number.parseInt(hex.slice(1, 3), 16),
  g: Number.parseInt(hex.slice(3, 5), 16),
  b: Number.parseInt(hex.slice(5, 7), 16),
  a: 1,
});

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

test("disabled group opacity is composed before contrast", () => {
  const white = color("#ffffff");
  const dangerFill = color("#c2410c");
  const page = white;
  // The raw token pair passes, which is why the old gate was blind.
  assert.ok(contrastRatio(white, dangerFill) >= 4.5);
  // A danger button at 0.6 group opacity does not pass.
  assert.ok(contrastWithOpacity(white, dangerFill, page, 0.6) < 4.5);

  // The shared disabled style is surface-3 with the muted label.
  for (const [label, surface, muted] of [
    ["light", "#e3e8e2", "#4d5a52"],
    ["dark", "#242a26", "#a3ada6"],
  ]) {
    assert.ok(
      contrastWithOpacity(color(muted), color(surface), page, 1) >= 4.5,
      label,
    );
  }
});

test("only the Refract wait timeout is retryable", () => {
  assert.equal(
    isRetryableRenderError(
      new Error("waitForFunction ... did not become truthy within 10s"),
    ),
    true,
  );
  assert.equal(
    isRetryableRenderError(new Error("page.goto: Timeout 10000ms exceeded")),
    true,
  );
  assert.equal(
    isRetryableRenderError(new Error("horizontal overflow on .card")),
    false,
  );
  assert.equal(isRetryableRenderError(new Error("contrast 2.82 below 4.5")), false);
});
