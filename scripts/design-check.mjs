#!/usr/bin/env node
// Deterministic design gate.
//
// 1. One browser captures the page matrix at the enforced viewports, runs the
//    pinned Refract overflow and clipping findings, and reports each step's
//    page and deadline on failure.
// 2. A Playwright pass checks contrast and keyboard focus.
// 3. A CSS pass checks tokens, !important, the scales, and the pink scope.
// 4. A source pass checks that dates go through ui/src/format.ts.
// 5. A rendered-page pass checks the type floor, one primary action, copy
//    hygiene, target size, and the status triple.
// 6. A text-rhythm pass measures the gaps between labels, controls, and help
//    at the contrast viewports. It first proves itself on two fixtures.
// 7. A fixed-overlay pass scrolls each page to its end and checks that no
//    fixed or sticky element covers a text node or control. It first proves
//    itself on two fixtures.
//
// Locked findings fail. Advisory findings print but do not fail. Existing debt
// lives in design/baseline.json, which must be updated with --update-baseline
// and reviewed.
import fs from "node:fs/promises";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { AxeBuilder } from "@axe-core/playwright";
import {
  adornmentVerdicts,
  blockRhythmVerdicts,
  collectAdornmentsInPage,
  collectBlockRhythmInPage,
  collectOverlayPairsInPage,
  collectRhythmPairsInPage,
  compositeColor,
  contrastRatio,
  contrastWithOpacity,
  copyPatterns,
  dateFormatterViolations,
  overlayVerdicts,
  pinkScopeViolations,
  relativeLuminance,
  rhythmVerdicts,
  shellViolations,
  subjectClasses,
  tsxClassNames,
} from "./design-rules.mjs";
import {
  DesignStepError,
  runPool,
  runStep,
  selectPages,
} from "./design-runs.mjs";
import {
  themeTokenDeclarations,
  tokenParityExemptions,
  tokenParityFindings,
} from "./token-parity.mjs";

const root = process.cwd();
const args = process.argv.slice(2);
const updateBaseline = args.includes("--update-baseline");
const baselineIssue = argument("--baseline-issue") ?? "UNASSIGNED";
const baseUrl = process.env.DESIGN_BASE_URL ?? "http://127.0.0.1:4199";
const refractCache = process.env.REFRACT_CACHE;
const today = new Date().toISOString().slice(0, 10);

if (!refractCache) {
  fail("REFRACT_CACHE is missing. Run scripts/design-check.sh.");
}

// A browser call can stall forever when the renderer runs out of resources
// (MSW-173). Every step has a deadline that names the page and the step, and
// the whole gate has a watchdog. One browser serves the whole matrix.
function seconds(name, fallback) {
  const value = Number(process.env[name] ?? fallback);
  return Number.isFinite(value) && value > 0 ? value * 1000 : fallback * 1000;
}

const stepTimeout = seconds("DESIGN_STEP_TIMEOUT", 30);
const launchTimeout = seconds("DESIGN_LAUNCH_TIMEOUT", 60);
const totalTimeout = seconds("DESIGN_TOTAL_TIMEOUT", 900);
const concurrency = Math.max(
  1,
  Number.parseInt(process.env.DESIGN_CONCURRENCY ?? "3", 10) || 3,
);

const policy = JSON.parse(await read("design/policy.json"));
const pages = JSON.parse(await read("design/pages.json"));
const baselinePath = "design/baseline.json";
const artifacts = "design/artifacts/refract";
const findings = new Map();

let matrix;
try {
  matrix = selectPages(pages.pages, argument("--only"));
} catch (error) {
  fail(error.message);
}
if (args.includes("--only") && !argument("--only")) {
  fail("--only needs a page name, for example --only mission");
}
if (args.includes("--only") && updateBaseline) {
  fail("--update-baseline needs the full matrix; do not combine it with --only");
}
if (matrix.length === 0) {
  fail("--only selected no pages");
}

// The contrast probe runs in the page. Install the same pure helpers that the
// unit tests cover so the browser and the test cannot drift.
const contrastHelperSource = `
${compositeColor.toString()}
${relativeLuminance.toString()}
${contrastRatio.toString()}
${contrastWithOpacity.toString()}
window.__designContrast = { contrastWithOpacity, contrastRatio };
`;

function argument(name) {
  const index = args.indexOf(name);
  return index >= 0 ? args[index + 1] : undefined;
}

function fail(message) {
  console.error(`design: ${message}`);
  process.exit(2);
}

async function read(file) {
  return fs.readFile(path.join(root, file), "utf8");
}

function ruleStatus(rule) {
  return policy.rules[rule]?.status ?? "advisory";
}

function record(rule, key, sample) {
  const current = findings.get(key) ?? { rule, count: 0, sample };
  current.count += 1;
  findings.set(key, current);
}

function emit(rule, key, sample) {
  record(rule, `${rule}|${key}`, sample);
}

// ---------------------------------------------------------------- static CSS

const cssFiles = [];
async function walk(directory) {
  for (const entry of await fs.readdir(directory, { withFileTypes: true })) {
    if (entry.name === "node_modules" || entry.name === "dist") {
      continue;
    }
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      await walk(full);
    } else if (entry.name.endsWith(".css")) {
      cssFiles.push(full);
    }
  }
}
await walk(path.join(root, "ui/src"));

// The SCSS entry point compiles to one CSS file. The gate checks the compiled
// CSS, as docs/CSS_STANDARD.md requires; Stylelint checks the SCSS source.
const scssEntry = path.join(root, "ui/src/App.scss");
if (await fs.stat(scssEntry).catch(() => null)) {
  const { compileAsync } = await import(
    pathToFileURL(path.join(root, "ui/node_modules/sass-embedded/dist/lib/index.mjs")).href
  ).catch(async () => import("sass-embedded"));
  const compiled = await compileAsync(scssEntry, { style: "expanded" });
  const out = path.join(root, "target/design/app.css");
  await fs.mkdir(path.dirname(out), { recursive: true });
  await fs.writeFile(out, compiled.css);
  cssFiles.push(out);
}

const tokenRanges = new Map();
function tokenRangesFor(css) {
  const ranges = [];
  const pattern = /(:root|\[data-theme=(?:"|')?(?:light|dark)(?:"|')?\])\s*\{[^}]*\}/g;
  let match;
  while ((match = pattern.exec(css)) !== null) {
    ranges.push([match.index, match.index + match[0].length]);
  }
  return ranges;
}

function lineOf(css, index) {
  return css.slice(0, index).split("\n").length;
}

function stripPixelValues(value) {
  return [...value.matchAll(/(-?\d+(?:\.\d+)?)px/g)].map((match) =>
    Number(match[1]),
  );
}

let hasReducedMotion = false;
let hasFocusVisible = false;
const tokenDeclarations = [];
for (const file of cssFiles) {
  const css = await fs.readFile(file, "utf8");
  const relative = path.relative(root, file).replaceAll(path.sep, "/");
  const ranges = tokenRangesFor(css);
  tokenRanges.set(relative, ranges);
  tokenDeclarations.push(...themeTokenDeclarations(css, relative));
  if (css.includes("prefers-reduced-motion")) {
    hasReducedMotion = true;
  }
  if (css.includes(":focus-visible")) {
    hasFocusVisible = true;
  }

  const tokens = [];
  for (const [start, end] of ranges) {
    tokens.push([start, end]);
  }
  const inTokenBlock = (index) =>
    tokens.some(([start, end]) => index >= start && index < end);

  // Raw colors outside token blocks.
  for (const match of css.matchAll(/#[0-9a-fA-F]{3,8}\b|\brgba?\([^)]*\)|\bhsla?\([^)]*\)/g)) {
    if (inTokenBlock(match.index)) {
      continue;
    }
    const sample = `${relative}:${lineOf(css, match.index)} ${match[0]}`;
    emit("raw-color", `${relative}|${match[0]}`, sample);
  }

  // !important. Motion overrides are allowed.
  for (const match of css.matchAll(/!important\b/g)) {
    const line = css.slice(
      css.lastIndexOf("\n", match.index) + 1,
      css.indexOf("\n", match.index) === -1
        ? css.length
        : css.indexOf("\n", match.index),
    );
    const allowed = (policy.rules.important?.allowedProperties ?? []).some(
      (property) => line.includes(property),
    );
    if (allowed) {
      continue;
    }
    emit("important", `${relative}`, `${relative}:${lineOf(css, match.index)}`);
  }

  // Brand pink belongs to the mark and the reveal only.
  for (const item of pinkScopeViolations(css)) {
    emit(
      "pink-scope",
      `${relative}|${item.selector}`,
      `${relative}:${item.line} ${item.selector}`,
    );
  }

  // Scale declarations.
  const declarations = [
    ["spacing-scale", /(?:padding|margin|gap|row-gap|column-gap)\s*:\s*([^;]+)/g],
    ["type-scale", /font-size\s*:\s*([^;]+)/g],
    ["radius-scale", /border-radius\s*:\s*([^;]+)/g],
  ];
  for (const [rule, pattern] of declarations) {
    for (const match of css.matchAll(pattern)) {
      const scale = policy.rules[rule]?.scale ?? [];
      for (const value of stripPixelValues(match[1])) {
        if (rule === "radius-scale" && value >= 999) {
          continue;
        }
        if (scale.includes(value)) {
          continue;
        }
        emit(
          rule,
          `${relative}|${value}`,
          `${relative}:${lineOf(css, match.index)} ${value}px`,
        );
      }
    }
  }

  for (const match of css.matchAll(/box-shadow\s*:\s*([^;]+)/g)) {
    const value = match[1].trim();
    if (value === "none" || value.includes("var(")) {
      continue;
    }
    emit("shadow-token", `${relative}`, `${relative}:${lineOf(css, match.index)}`);
  }
}

// Every theme declares the same token names. A token that exists in one theme
// can never be missing from another, so it cannot silently fall back.
for (const finding of tokenParityFindings(
  tokenDeclarations,
  tokenParityExemptions,
  today,
)) {
  emit("token-parity", finding.key, finding.message);
}

// ------------------------------------------------------------ static source

const sourceFiles = [];
async function walkSource(directory) {
  for (const entry of await fs.readdir(directory, { withFileTypes: true })) {
    if (entry.name === "node_modules" || entry.name === "dist") {
      continue;
    }
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      await walkSource(full);
    } else if (/\.(ts|tsx|js|jsx|mjs)$/.test(entry.name)) {
      sourceFiles.push(full);
    }
  }
}
await walkSource(path.join(root, "ui/src"));
const formatterFiles = new Set(
  policy.rules["single-date-formatter"]?.allowedFiles ?? ["ui/src/format.ts"],
);
for (const file of sourceFiles) {
  const relative = path.relative(root, file).replaceAll(path.sep, "/");
  if (formatterFiles.has(relative)) {
    continue;
  }
  const source = await fs.readFile(file, "utf8");
  for (const item of dateFormatterViolations(source)) {
    emit(
      "single-date-formatter",
      `${relative}|${item.match}`,
      `${relative}:${item.line} ${item.match}`,
    );
  }
}

if (!hasReducedMotion) {
  emit("reduced-motion", "ui/src", "no prefers-reduced-motion rule");
}
if (!hasFocusVisible) {
  emit("focus-visible", "ui/src", "no :focus-visible rule");
}

// ------------------------------------------------------------- browser pass

const renderedViewport = pages.renderedViewport ?? "1280x800";
const shellViewports = pages.shellViewports ?? ["1280x800", "1024x700"];
// The capture covers every enforced viewport, including the rendered one.
const captureViewports = [...new Set([renderedViewport, ...pages.viewports])];
const typeFloor = policy.rules["type-floor"]?.minPx ?? 12;
const copySources = copyPatterns.map(({ id, pattern }) => [id, pattern.source, pattern.flags]);
const inFlight = new Set();
let finishedPages = 0;

const watchdog = setTimeout(() => {
  console.error(
    `design: the gate did not finish within ${Math.round(totalTimeout / 1000)}s (DESIGN_TOTAL_TIMEOUT).`,
  );
  console.error(
    `design: still running: ${[...inFlight].join(", ") || "no page step"}`,
  );
  console.error(
    "design: close other browsers, or run one page with --only <name>.",
  );
  process.exit(1);
}, totalTimeout);

const { chromium } = await import(
  pathToFileURL(path.join(refractCache, "packages/core/node_modules/playwright/index.mjs"))
);
const { collectFindings } = await import(
  pathToFileURL(path.join(refractCache, "packages/core/dist/index.js"))
);
const browser = await runStep(
  "browser",
  "launch chromium",
  () =>
    chromium.launch({
      headless: true,
      timeout: launchTimeout,
      // A local Chromium can be used when the bundled one cannot open the
      // app's modules (CHROMIUM_PATH, as docs/ui/capture.sh reads it). CI
      // sets nothing.
      executablePath: process.env.CHROMIUM_PATH || undefined,
    }),
  launchTimeout + 5_000,
).catch((error) => {
  clearTimeout(watchdog);
  console.error(`design: ${error.message ?? error}`);
  console.error(
    "design: chromium did not start. Run scripts/install-refract.sh to install the pinned browser.",
  );
  process.exit(1);
});


// ------------------------------------------------------- unstyled classes
// A class used in a TSX className needs a rule that styles it as the subject.
// A class seen only as an ancestor (`.error-code code`) does not count: that
// is how a merge dropped `.field` and `.error-code` without a finding.
{
  const allow = policy.rules["unstyled-class"]?.allow ?? {};
  const css = (
    await Promise.all(cssFiles.map((file) => fs.readFile(file, "utf8")))
  ).join("\n");
  const styled = subjectClasses(css);
  const tsxFiles = [];
  async function walkTsx(directory) {
    for (const entry of await fs.readdir(directory, { withFileTypes: true })) {
      const full = path.join(directory, entry.name);
      if (entry.isDirectory()) {
        if (entry.name !== "node_modules" && entry.name !== "dist") {
          await walkTsx(full);
        }
      } else if (entry.name.endsWith(".tsx") && !entry.name.includes(".test.")) {
        tsxFiles.push(full);
      }
    }
  }
  await walkTsx(path.join(root, "ui/src"));
  for (const file of tsxFiles) {
    const relative = path.relative(root, file);
    for (const { name, line } of tsxClassNames(await fs.readFile(file, "utf8"))) {
      if (styled.has(name) || name in allow) continue;
      emit(
        "unstyled-class",
        `${relative}|${name}`,
        `${relative}:${line} uses .${name}, which no CSS rule styles as its subject`,
      );
    }
  }
}

// ------------------------------------------------------------ text rhythm
const rhythmRule = policy.rules["text-rhythm"];
const rhythmAllow = rhythmRule?.allow ?? {};
function emitRhythm(pageId, viewport, records) {
  for (const failure of rhythmVerdicts(records, rhythmRule)) {
    const { record } = failure;
    const pattern = `${record.common} :: ${record.aDescribe} -> ${record.bDescribe}`;
    if (pattern in rhythmAllow) continue;
    emit(
      "text-rhythm",
      `${pageId}|${viewport}|${pattern}|${failure.kind}`,
      `${pageId} ${viewport} ${pattern}: "${record.aText}" -> "${record.bText}" ${failure.reason}`,
    );
  }
}
if (rhythmRule) {
  // Self-test: the cramped fixture must fail and the fixed one must pass.
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  for (const [expect, file] of Object.entries(rhythmRule.fixtures)) {
    await page.setContent(await read(file));
    const failures = rhythmVerdicts(
      await page.evaluate(collectRhythmPairsInPage, rhythmRule),
      rhythmRule,
    );
    if ((expect === "fail") !== failures.length > 0) {
      emit(
        "text-rhythm",
        `self-test|${file}`,
        `text-rhythm self-test: ${file} must ${expect}, but it has ${failures.length} findings`,
      );
    }
  }
  await context.close();
}

// ------------------------------------------------------------ block rhythm
const blockRule = policy.rules["block-rhythm"];
function emitBlockRhythm(pageId, viewport, records) {
  for (const failure of blockRhythmVerdicts(records, blockRule)) {
    const { record } = failure;
    emit(
      "block-rhythm",
      `${pageId}|${viewport}|${record.container}|${record.a}->${record.b}|${failure.kind}`,
      `${pageId} ${viewport} ${record.container} ${record.a} -> ${record.b}: ${failure.reason}`,
    );
  }
}
if (blockRule) {
  // Self-test: the flush banner must fail and the spaced one must pass.
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  for (const [expect, file] of Object.entries(blockRule.fixtures)) {
    await page.setContent(await read(file));
    const failures = blockRhythmVerdicts(
      await page.evaluate(collectBlockRhythmInPage, blockRule),
      blockRule,
    );
    if ((expect === "fail") !== failures.length > 0) {
      emit(
        "block-rhythm",
        `self-test|${file}`,
        `block-rhythm self-test: ${file} must ${expect}, but it has ${failures.length} findings`,
      );
    }
  }
  await context.close();
}

// ------------------------------------------------------ trailing adornment
const adornmentRule = policy.rules["trailing-adornment"];
function emitAdornment(pageId, viewport, records) {
  for (const failure of adornmentVerdicts(records, adornmentRule)) {
    const { record } = failure;
    emit(
      "trailing-adornment",
      `${pageId}|${viewport}|${record.field}|${failure.kind}`,
      `${pageId} ${viewport} ${record.field}: ${failure.reason}`,
    );
  }
}
if (adornmentRule) {
  // Self-test: the 4 px right inset must fail and the even one must pass.
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  for (const [expect, file] of Object.entries(adornmentRule.fixtures)) {
    await page.setContent(await read(file));
    const failures = adornmentVerdicts(
      await page.evaluate(collectAdornmentsInPage, adornmentRule),
      adornmentRule,
    );
    if ((expect === "fail") !== failures.length > 0) {
      emit(
        "trailing-adornment",
        `self-test|${file}`,
        `trailing-adornment self-test: ${file} must ${expect}, but it has ${failures.length} findings`,
      );
    }
  }
  await context.close();
}

// ---------------------------------------------------------- fixed overlay
const overlayRule = policy.rules["fixed-overlay"];
const overlayAllow = overlayRule?.allow ?? {};
function emitOverlay(pageId, viewport, pairs) {
  for (const hit of overlayVerdicts(pairs, overlayRule)) {
    const pattern = `${hit.overlay.describe} :: ${hit.atom.describe}`;
    if (pattern in overlayAllow) continue;
    emit(
      "fixed-overlay",
      `${pageId}|${viewport}|${pattern}|${hit.atom.text}`,
      `${pageId} ${viewport} ${hit.overlay.describe} (${hit.overlay.position}) covers ${hit.atom.control ? "the control" : "the text"} "${hit.atom.text}" in ${hit.atom.describe}`,
    );
  }
}
if (overlayRule) {
  // Self-test: the covered fixture must fail and the clear one must pass.
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  for (const [expect, file] of Object.entries(overlayRule.fixtures)) {
    await page.setContent(await read(file));
    const hits = overlayVerdicts(
      await page.evaluate(collectOverlayPairsInPage, overlayRule),
      overlayRule,
    );
    if ((expect === "fail") !== hits.length > 0) {
      emit(
        "fixed-overlay",
        `self-test|${file}`,
        `fixed-overlay self-test: ${file} must ${expect}, but it has ${hits.length} findings`,
      );
    }
  }
  await context.close();
}

const contrastTotals = { pages: 0, withText: 0, skipped: 0 };

async function openPage(pageDef, step, options) {
  return runStep(
    pageDef.id,
    `${step}: new context`,
    async () => {
      const context = await browser.newContext({
        deviceScaleFactor: 1,
        ...options,
      });
      const page = await context.newPage();
      page.setDefaultTimeout(stepTimeout);
      page.setDefaultNavigationTimeout(stepTimeout);
      return { context, page };
    },
    stepTimeout,
  );
}

async function closeContext(pageDef, context) {
  await runStep(pageDef.id, "close context", () => context.close(), 10_000).catch(
    () => undefined,
  );
}

// One capture. Lazy images and running animations would make the shot differ
// from the audit, so load the images and freeze the animations first.
async function capture(pageDef, page, file, viewport) {
  await runStep(
    pageDef.id,
    `${viewport}: load images`,
    () =>
      page.evaluate(async () => {
        const images = [...document.querySelectorAll("img")];
        for (const image of images) {
          if (image.loading === "lazy") {
            image.loading = "eager";
          }
        }
        await Promise.race([
          Promise.all(images.map((image) => image.decode().catch(() => undefined))),
          new Promise((resolve) => setTimeout(resolve, 5_000)),
        ]);
      }),
    stepTimeout,
  );
  try {
    await runStep(
      pageDef.id,
      `${viewport}: screenshot`,
      () =>
        page.screenshot({
          path: file,
          fullPage: true,
          animations: "disabled",
          timeout: stepTimeout,
        }),
      stepTimeout + 1_000,
    );
  } catch (error) {
    const text = error?.message ?? "";
    if (!/capture screenshot|captureScreenshot|too large|exceeds/i.test(text)) {
      throw error;
    }
    console.warn(
      `design: ${pageDef.id} ${viewport} is too tall for a full-page capture; the image is truncated`,
    );
    await runStep(
      pageDef.id,
      `${viewport}: screenshot (truncated)`,
      () =>
        page.screenshot({
          path: file,
          animations: "disabled",
          timeout: stepTimeout,
        }),
      stepTimeout + 1_000,
    );
  }
}

const findingRules = {
  horizontal_overflow: "horizontal-overflow",
  element_clipped: "element-clipped",
  text_overflow: "text-overflow",
  viewport_meta_missing: "viewport-meta",
};

// The rendered-page checks at the audit viewport.
async function renderedChecks(pageDef, page) {
  const audit = await runStep(
    pageDef.id,
    "rendered audit",
    () => page.evaluate(renderedAuditInPage, { typeFloor, copySources }),
    stepTimeout,
  );
  for (const item of audit.typeFloor) {
    emit(
      "type-floor",
      `${pageDef.id}|${item.selector}|${item.size}`,
      `${pageDef.id} ${item.selector} ${item.size}px "${item.text}"`,
    );
  }
  for (const item of audit.primary) {
    emit(
      "one-primary",
      `${pageDef.id}|${item.scope}`,
      `${pageDef.id} ${item.scope} has ${item.count} primary buttons: ${item.labels}`,
    );
  }
  for (const item of audit.copy) {
    emit(
      "copy-hygiene",
      `${pageDef.id}|${item.rule}|${item.match}`,
      `${pageDef.id} ${item.selector} [${item.rule}] "${item.text}"`,
    );
  }
  for (const item of audit.target) {
    emit(
      "target-size",
      `${pageDef.id}|${item.selector}`,
      `${pageDef.id} ${item.selector} ${item.width}x${item.height} "${item.text}"`,
    );
  }
  for (const item of audit.actionColor) {
    emit(
      "action-color",
      `${pageDef.id}|${item.selector}|${item.text}`,
      `${pageDef.id} ${item.selector} "${item.text}" uses the action text color`,
    );
  }
  for (const item of audit.status) {
    emit(
      "status-triple",
      `${pageDef.id}|${item.selector}`,
      `${pageDef.id} ${item.selector} "${item.text}" missing ${item.missing}`,
    );
  }
  // The overlap rule proves itself on the fixture pages: one page must report
  // a collision, one must report none. A change to the rule that stops it
  // working fails here instead of passing every page silently.
  if (pageDef.fixture) {
    const expected = pageDef.fixture === "overlap-fail";
    if ((audit.overlap.length > 0) !== expected) {
      emit(
        "rule-self-test",
        `${pageDef.id}|overlap`,
        `${pageDef.id} expected ${expected ? "an overlap finding" : "no overlap finding"}, found ${audit.overlap.length}`,
      );
    }
  }
  for (const item of audit.overlap) {
    if (pageDef.fixture) {
      continue;
    }
    emit(
      "overlap",
      `${pageDef.id}|${item.selector}|${item.control}`,
      `${pageDef.id} ${item.selector} "${item.text}" at ${item.rect} overlaps ${item.control} "${item.controlText}" at ${item.controlRect}`,
    );
  }
  if (pageDef.id === "mission-fill-in") {
    const ratio = await runStep(
      pageDef.id,
      "selected border contrast",
      () =>
        page.evaluate(() => {
          const selected = document.querySelector(".eligible-person--selected");
          if (!selected) {
            return null;
          }
          const parse = (value) => {
            const match = value.match(/rgba?\(([^)]+)\)/);
            if (!match) {
              return null;
            }
            const [r, g, b, a = 1] = match[1].split(",").map(Number);
            return { r, g, b, a };
          };
          const luminance = ({ r, g, b }) => {
            const channel = (value) => {
              const unit = value / 255;
              return unit <= 0.03928 ? unit / 12.92 : ((unit + 0.055) / 1.055) ** 2.4;
            };
            return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
          };
          const border = parse(getComputedStyle(selected).borderTopColor);
          let background = null;
          let node = selected;
          while (node && !background) {
            const color = parse(getComputedStyle(node).backgroundColor);
            if (color && color.a >= 1) {
              background = color;
            }
            node = node.parentElement;
          }
          if (!border || !background) {
            return null;
          }
          const a = luminance(border);
          const b = luminance(background);
          return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
        }),
      stepTimeout,
    );
    if (ratio !== null && ratio < 3) {
      emit(
        "selection-contrast",
        `${pageDef.id}|selected-border`,
        `${pageDef.id} selected candidate border is ${ratio.toFixed(2)}:1`,
      );
    }
  }
  if (pageDef.id === "people-menu") {
    const menu = await runStep(
      pageDef.id,
      "menu bounds",
      () =>
        page.evaluate(() => {
          const panel = document.querySelector(".row-menu__panel");
          if (!panel) {
            return "missing";
          }
          const rect = panel.getBoundingClientRect();
          if (
            rect.left < 0 ||
            rect.top < 0 ||
            rect.right > window.innerWidth ||
            rect.bottom > window.innerHeight
          ) {
            return `${Math.round(rect.left)},${Math.round(rect.top)}..${Math.round(rect.right)},${Math.round(rect.bottom)}`;
          }
          return null;
        }),
      stepTimeout,
    );
    if (menu) {
      emit(
        "menu-clipped",
        `${pageDef.id}|row-menu`,
        `${pageDef.id} participant menu is outside the viewport: ${menu}`,
      );
    }
  }
  if (pageDef.id.startsWith("plan")) {
    const overlap = await runStep(
      pageDef.id,
      "planner overlap",
      () =>
        page.evaluate(() => {
          const card = document.querySelector(".matrix-card");
          const table = card?.querySelector("table");
          const aside = document.querySelector(".planner-aside");
          if (!card || !table || !aside) {
            return null;
          }
          const left = table.getBoundingClientRect();
          const right = aside.getBoundingClientRect();
          const intersects =
            left.right > right.left + 1 &&
            left.left < right.right - 1 &&
            left.bottom > right.top + 1 &&
            left.top < right.bottom - 1;
          return intersects
            ? {
                table: `${Math.round(left.left)}..${Math.round(left.right)}`,
                aside: `${Math.round(right.left)}..${Math.round(right.right)}`,
              }
            : null;
        }),
      stepTimeout,
    );
    if (overlap) {
      emit(
        "planner-overlap",
        `${pageDef.id}|matrix-aside`,
        `${pageDef.id} matrix ${overlap.table} overlaps the Groups rail ${overlap.aside}`,
      );
    }
  }
}

async function shellChecks(pageDef, page) {
  const snapshot = await runStep(
    pageDef.id,
    "shell zones",
    () => page.evaluate(shellSnapshotInPage),
    stepTimeout,
  );
  for (const problem of shellViolations(snapshot)) {
    emit("shell", `${pageDef.id}|${problem}`, `${pageDef.id} ${problem}`);
  }
}

async function contrastChecks(pageDef, url) {
  for (const viewport of pages.contrastViewports) {
    const [width, height] = viewport.split("x").map(Number);
    const { context, page } = await openPage(pageDef, `${viewport} contrast`, {
      viewport: { width, height },
    });
    try {
      await runStep(
        pageDef.id,
        `${viewport}: install contrast helpers`,
        () => page.addInitScript({ content: contrastHelperSource }),
        stepTimeout,
      );
      await ready(page, url, pageDef, `${viewport} contrast`);
      if (viewport === renderedViewport) {
        const placeholders = await runStep(
          pageDef.id,
          "unrendered placeholders",
          () =>
            page.evaluate(() =>
              [...document.body.innerText.matchAll(/\{[a-z]\w*\}/g)].map((m) => m[0]),
            ),
          stepTimeout,
        );
        for (const placeholder of new Set(placeholders)) {
          emit(
            "unrendered-placeholder",
            `${pageDef.id}|${placeholder}`,
            `${pageDef.id} shows the literal text ${placeholder}`,
          );
        }
        const axe = await runStep(
          pageDef.id,
          "axe analysis",
          () =>
            new AxeBuilder({ page })
              .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
              .analyze(),
          stepTimeout,
        );
        for (const violation of axe.violations) {
          if (!["serious", "critical"].includes(violation.impact ?? "")) {
            continue;
          }
          if (process.env.AXE_VERBOSE) {
            console.log("AXE", violation.id, JSON.stringify(violation.nodes[0], null, 1));
          }
          emit(
            "axe",
            `${pageDef.id}|${violation.id}`,
            `${pageDef.id} ${violation.id}: ${violation.help} (${violation.nodes.length} nodes, first: ${violation.nodes[0]?.target?.join(" ") ?? "?"})`,
          );
        }
      }
      const contrast = await runStep(
        pageDef.id,
        `${viewport}: contrast probe`,
        () => page.evaluate(contrastInPage),
        stepTimeout,
      );
      contrastTotals.pages += 1;
      contrastTotals.withText += contrast.withText;
      contrastTotals.skipped += contrast.skippedBackground;
      for (const item of contrast.results) {
        emit(
          "color-contrast",
          `${pageDef.id}|${viewport}|${item.selector}`,
          `${pageDef.id} ${viewport} ${item.selector} ratio ${item.ratio} required ${item.required} "${item.text}"`,
        );
      }
    } finally {
      await closeContext(pageDef, context);
    }
  }
}

async function focusChecks(pageDef, url) {
  for (const viewport of pages.focusViewports) {
    const [width, height] = viewport.split("x").map(Number);
    const { context, page } = await openPage(pageDef, `${viewport} focus`, {
      viewport: { width, height },
    });
    try {
      await ready(page, url, pageDef, `${viewport} focus`);
      const results = await runStep(
        pageDef.id,
        `${viewport}: focus walk`,
        () => focusInPage(page),
        stepTimeout * 2,
      );
      for (const item of results) {
        emit(
          "focus-visible",
          `${pageDef.id}|${viewport}|${item.selector}`,
          `${pageDef.id} ${viewport} ${item.selector}`,
        );
      }
    } finally {
      await closeContext(pageDef, context);
    }
  }
}

const fixtureCache = new Map();
// A fixture page is a static file under design/fixtures/. It goes to the
// browser as a data url, so it needs no server route and never reaches the app
// bundle.
async function pageUrl(pageDef) {
  if (!pageDef.fixture) {
    return `${baseUrl}/?${pageDef.query}`;
  }
  const file = `design/fixtures/${pageDef.fixture}.html`;
  if (!fixtureCache.has(file)) {
    fixtureCache.set(file, await read(file));
  }
  return `data:text/html;charset=utf-8,${encodeURIComponent(fixtureCache.get(file))}`;
}

async function auditPage(pageDef) {
  const url = await pageUrl(pageDef);
  const out = path.join(root, artifacts, pageDef.id);
  const began = Date.now();
  console.log(
    `design: [${finishedPages + inFlight.size}/${matrix.length}] ${pageDef.id} start`,
  );
  inFlight.add(pageDef.id);
  let outcome = "failed";
  try {
    await fs.rm(out, { recursive: true, force: true });
    await fs.mkdir(out, { recursive: true });
    for (const viewport of captureViewports) {
      const [width, height] = viewport.split("x").map(Number);
      const { context, page } = await openPage(pageDef, viewport, {
        viewport: { width, height },
      });
      try {
        await ready(page, url, pageDef, viewport);
        // Refract froze motion before it collected findings. Keep the audit,
        // the capture, and the findings on the same static layout.
        await runStep(
          pageDef.id,
          `${viewport}: freeze motion`,
          () =>
            page.addStyleTag({
              content:
                "*,*::before,*::after{animation-duration:0s!important;animation-delay:0s!important;transition-duration:0s!important;transition-delay:0s!important;}",
            }),
          stepTimeout,
        );
        if (viewport === renderedViewport) {
          await renderedChecks(pageDef, page);
        }
        // Text rhythm at each contrast viewport: 1024 stacks columns that
        // sit side by side at 1280.
        if (rhythmRule && pages.contrastViewports.includes(viewport)) {
          emitRhythm(
            pageDef.id,
            viewport,
            await runStep(
              pageDef.id,
              `${viewport}: text rhythm`,
              () => page.evaluate(collectRhythmPairsInPage, rhythmRule),
              stepTimeout,
            ),
          );
        }
        // Block rhythm on every captured page: the gap between stacked
        // blocks, and the gap after a banner. Computed styles only.
        if (blockRule) {
          emitBlockRhythm(
            pageDef.id,
            viewport,
            await runStep(
              pageDef.id,
              `${viewport}: block rhythm`,
              () => page.evaluate(collectBlockRhythmInPage, blockRule),
              stepTimeout,
            ),
          );
        }
        if (adornmentRule) {
          emitAdornment(
            pageDef.id,
            viewport,
            await runStep(
              pageDef.id,
              `${viewport}: trailing adornment`,
              () => page.evaluate(collectAdornmentsInPage, adornmentRule),
              stepTimeout,
            ),
          );
        }
        // A fixed or sticky overlay must not cover the content it scrolls
        // over. The collector scrolls to the end and restores the position.
        if (overlayRule) {
          emitOverlay(
            pageDef.id,
            viewport,
            await runStep(
              pageDef.id,
              `${viewport}: fixed overlay`,
              () => page.evaluate(collectOverlayPairsInPage, overlayRule),
              stepTimeout,
            ),
          );
        }
        await capture(pageDef, page, path.join(out, `${viewport}.png`), viewport);
        // A fixture page proves one rule in isolation; it has no app shell.
        if (shellViewports.includes(viewport) && !pageDef.fixture) {
          await shellChecks(pageDef, page);
        }
        const shotFindings = await runStep(
          pageDef.id,
          `${viewport}: overflow findings`,
          () => collectFindings(page, false),
          stepTimeout,
        );
        for (const finding of shotFindings) {
          const rule = findingRules[finding.type];
          if (!rule) {
            continue;
          }
          const selector = finding.selector ?? "document";
          emit(
            rule,
            `${pageDef.id}|${viewport}|${selector}`,
            `${pageDef.id} ${viewport} ${finding.type} ${finding.detail ?? ""} ${selector}`,
          );
        }
      } finally {
        await closeContext(pageDef, context);
      }
    }
    if (pageDef.id === "mission-fill-in") {
      const { context, page } = await openPage(pageDef, "forced colors", {
        viewport: { width: 1280, height: 800 },
        forcedColors: "active",
      });
      try {
        await ready(page, url, pageDef, "forced colors");
        const ok = await runStep(
          pageDef.id,
          "forced colors border",
          () =>
            page.evaluate(() => {
              const selected = document.querySelector(".eligible-person--selected");
              if (!selected) {
                return true;
              }
              const style = getComputedStyle(selected);
              return Number.parseFloat(style.borderTopWidth) >= 2;
            }),
          stepTimeout,
        );
        if (!ok) {
          emit(
            "selection-forced-colors",
            `${pageDef.id}|selected-border`,
            `${pageDef.id} selected candidate loses its border in forced colors`,
          );
        }
      } finally {
        await closeContext(pageDef, context);
      }
    }
    if (pageDef.contrast) {
      await contrastChecks(pageDef, url);
    }
    if (pageDef.focus) {
      await focusChecks(pageDef, url);
    }
    outcome = "done";
  } finally {
    inFlight.delete(pageDef.id);
    finishedPages += 1;
    console.log(
      `design: [${finishedPages}/${matrix.length}] ${pageDef.id} ${outcome} in ${((Date.now() - began) / 1000).toFixed(1)}s`,
    );
  }
}

// The shell rule must fail on a page whose sidebar scrolls out. This page is
// broken on purpose: the gate fails when the rule misses it, so a green matrix
// cannot come from a rule that never fires.
async function shellFixtureCheck() {
  const def = { id: "shell-fixture" };
  const { context, page } = await openPage(def, "must-fail fixture", {
    viewport: { width: 1280, height: 800 },
  });
  try {
    await runStep(
      "shell-fixture",
      "load the known-bad page",
      () =>
        page.setContent(
          `<!doctype html><html><body style="margin:0">
<div class="topbar" style="height:48px"></div>
<div class="band" style="height:3px"></div>
<aside class="sidebar" style="position:absolute;top:51px;left:0;width:200px">
  <nav><button class="nav-item" style="display:block;width:190px;height:36px">Mission control</button></nav>
  <nav style="position:absolute;top:5000px"><button class="nav-item" style="display:block;width:190px;height:36px">Settings</button></nav>
</aside>
<div style="height:6000px"></div>
</body></html>`,
          { waitUntil: "domcontentloaded" },
        ),
      stepTimeout,
    );
    await runStep(
      "shell-fixture",
      "scroll the page down",
      () => page.evaluate(() => window.scrollTo(0, 1200)),
      stepTimeout,
    );
    const snapshot = await runStep(
      "shell-fixture",
      "shell audit",
      () => page.evaluate(shellSnapshotInPage),
      stepTimeout,
    );
    const problems = shellViolations(snapshot);
    if (problems.length === 0) {
      fail("the shell rule missed the known-bad page where the sidebar scrolls out");
    }
    console.log(
      `design: shell must-fail fixture caught ${problems.length} violation(s), as expected`,
    );
  } finally {
    await closeContext(def, context);
  }
}

try {
  await runPool(matrix, concurrency, auditPage);
} catch (error) {
  clearTimeout(watchdog);
  if (error instanceof DesignStepError) {
    console.error(`design: ${error.message}`);
    console.error(
      "design: a browser step stopped responding. Close other browsers, raise DESIGN_STEP_TIMEOUT on a slow machine, or run one page with --only <name>.",
    );
  } else if (error.page) {
    console.error(`design: ${error.message}`);
  } else {
    console.error(`design: ${error.stack ?? error}`);
  }
  await browser.close().catch(() => undefined);
  process.exit(1);
}

try {
  await shellFixtureCheck();
} catch (error) {
  clearTimeout(watchdog);
  console.error(
    `design: the shell must-fail fixture failed: ${error.message ?? error}`,
  );
  await browser.close().catch(() => undefined);
  process.exit(1);
}

await runStep("browser", "close", () => browser.close(), 15_000).catch(
  () => undefined,
);
clearTimeout(watchdog);

async function ready(page, url, pageDef, step) {
  await runStep(
    pageDef.id,
    `${step}: navigate to ${url}`,
    () => page.goto(url, { waitUntil: "domcontentloaded", timeout: stepTimeout }),
    stepTimeout + 1_000,
  );
  await runStep(
    pageDef.id,
    `${step}: wait for data-app-status="ready"`,
    () =>
      page.waitForFunction(
        () => document.querySelector('[data-app-status="ready"]') !== null,
        undefined,
        { timeout: stepTimeout },
      ),
    stepTimeout + 1_000,
  );
  await runStep(
    pageDef.id,
    `${step}: load fonts`,
    () => page.evaluate(() => document.fonts.ready.then(() => true)),
    stepTimeout,
  );
  await page.waitForTimeout(350);
}

async function focusInPage(page) {
  const results = [];
  await page.keyboard.press("Tab");
  for (let index = 0; index < 14; index += 1) {
    const info = await page.evaluate(() => {
      const element = document.activeElement;
      if (!element || element === document.body) {
        return null;
      }
      const style = getComputedStyle(element);
      const tag = element.tagName.toLowerCase();
      const classes = [...element.classList].slice(0, 2);
      const selector = `${tag}${element.id ? `#${element.id}` : ""}${
        classes.length ? `.${classes.join(".")}` : ""
      }`;
      // A focus ring is required on keyboard-operated controls. A heading or
      // a note that receives focus on purpose (tabindex="-1") is announced by
      // the screen reader and deliberately shows no ring, so it is exempt.
      const interactive = element.matches(
        "button, a[href], input, select, textarea, summary, [role='button'], [role='link'], [role='tab'], [role='menuitem'], [role='option'], [tabindex='0']",
      );
      const programmatic = element.matches(
        "h1, h2, h3, h4, h5, h6, p, main, .visually-hidden, [tabindex='-1']",
      );
      return {
        selector,
        interactive,
        programmatic,
        disabled: "disabled" in element && element.disabled,
        outlineStyle: style.outlineStyle,
        outlineWidth: style.outlineWidth,
        boxShadow: style.boxShadow,
        focusVisible: element.matches(":focus-visible"),
      };
    });
    if (
      info &&
      !info.disabled &&
      info.interactive &&
      !info.programmatic &&
      info.outlineStyle === "none" &&
      info.boxShadow === "none"
    ) {
      results.push(info);
    }
    await page.keyboard.press("Tab");
  }
  return results;
}

function shellSnapshotInPage() {
  const rect = (el) => {
    if (!el) {
      return null;
    }
    const box = el.getBoundingClientRect();
    return {
      top: box.top,
      left: box.left,
      bottom: box.bottom,
      right: box.right,
    };
  };
  const sidebar = document.querySelector(".sidebar");
  const navs = [...document.querySelectorAll(".sidebar nav")];
  const firstNav = navs[0];
  const lastNav = navs[navs.length - 1];
  const first = firstNav ? firstNav.querySelector(".nav-item") : null;
  const last = lastNav ? lastNav.querySelector(".nav-item:last-child") : null;
  const content =
    document.querySelector("#main") ?? document.querySelector(".content");
  const measure = () => ({
    first: rect(first),
    last: rect(last),
    topbar: rect(document.querySelector(".topbar")),
    band: rect(document.querySelector(".band")),
    sidebarScrollTop: sidebar ? sidebar.scrollTop : 0,
    contentScrollTop: content ? content.scrollTop : 0,
  });
  const atTop = measure();
  if (content) {
    content.scrollTop = content.scrollHeight;
  }
  const atBottom = measure();
  const scroller = document.scrollingElement ?? document.documentElement;
  const before = scroller.scrollTop;
  window.scrollTo(0, before + 200);
  const pageScroll = scroller.scrollTop - before;
  window.scrollTo(0, before);
  if (content) {
    content.scrollTop = 0;
  }
  return {
    viewport: { width: window.innerWidth, height: window.innerHeight },
    atTop,
    atBottom,
    pageScroll,
  };
}

function renderedAuditInPage({ typeFloor, copySources }) {
  const copyPatterns = copySources.map(([id, source, flags]) => [
    id,
    new RegExp(source, flags),
  ]);
  const describe = (element) => {
    const tag = element.tagName.toLowerCase();
    const classes = [...element.classList].slice(0, 2);
    return `${tag}${element.id ? `#${element.id}` : ""}${
      classes.length ? `.${classes.join(".")}` : ""
    }`;
  };
  const visible = (element) => {
    if (element.closest("[aria-hidden='true'], .visually-hidden")) {
      return false;
    }
    // A closed details keeps the layout boxes of its content, so its text has
    // a real rect even though nothing paints. Only the summary shows.
    for (let node = element; node; node = node.parentElement) {
      if (node.tagName === "DETAILS" && !node.open) {
        const summary = node.querySelector(":scope > summary");
        if (!summary || !summary.contains(element)) {
          return false;
        }
        break;
      }
    }
    const style = getComputedStyle(element);
    if (
      style.display === "none" ||
      style.visibility === "hidden" ||
      Number(style.opacity) === 0
    ) {
      return false;
    }
    const rect = element.getBoundingClientRect();
    return rect.width > 1 && rect.height > 1;
  };
  const result = {
    typeFloor: [],
    primary: [],
    copy: [],
    target: [],
    status: [],
    actionColor: [],
    overlap: [],
  };

  // Type floor and copy hygiene over visible text nodes.
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  const seen = new Set();
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const text = node.textContent.replace(/\s+/g, " ").trim();
    const parent = node.parentElement;
    if (!text || !parent || seen.has(parent) || !visible(parent)) {
      continue;
    }
    if (parent.closest("script, style, noscript")) {
      continue;
    }
    seen.add(parent);
    const size = Number.parseFloat(getComputedStyle(parent).fontSize);
    if (size + 0.01 < typeFloor) {
      result.typeFloor.push({
        selector: describe(parent),
        size,
        text: text.slice(0, 60),
      });
    }
    if (parent.closest("code, kbd")) {
      continue;
    }
    for (const [id, pattern] of copyPatterns) {
      const match = text.match(pattern);
      if (match) {
        result.copy.push({
          rule: id,
          match: match[0],
          selector: describe(parent),
          text: text.slice(0, 80),
        });
      }
    }
  }

  // One primary button per page, and one per open dialog.
  const dialogs = [...document.querySelectorAll("[role='dialog'], [role='alertdialog']")]
    .filter((dialog) => visible(dialog) && !dialog.parentElement.closest("[role='dialog']"));
  const primaries = [...document.querySelectorAll(".button--primary")].filter(visible);
  const scopes = new Map([["page", []]]);
  for (const button of primaries) {
    const dialog = dialogs.find((candidate) => candidate.contains(button));
    const key = dialog
      ? `dialog ${dialog.getAttribute("aria-label") ?? document.getElementById(dialog.getAttribute("aria-labelledby") ?? "")?.textContent ?? describe(dialog)}`
      : "page";
    scopes.set(key, [...(scopes.get(key) ?? []), button]);
  }
  for (const [scope, buttons] of scopes) {
    if (buttons.length > 1) {
      result.primary.push({
        scope,
        count: buttons.length,
        labels: buttons.map((button) => button.textContent.trim()).join(" | "),
      });
    }
  }

  // Target size: 24 by 24 CSS pixels. Inline links in a sentence are exempt.
  const interactive = document.querySelectorAll(
    "button, a[href], input:not([type='hidden']), select, textarea, [role='button'], summary",
  );
  for (const element of interactive) {
    if (!visible(element)) {
      continue;
    }
    const rect = element.getBoundingClientRect();
    if (rect.width + 0.5 >= 24 && rect.height + 0.5 >= 24) {
      continue;
    }
    const style = getComputedStyle(element);
    const parent = element.parentElement;
    const inSentence =
      style.display === "inline" ||
      (parent &&
        [...parent.childNodes].some(
          (node) =>
            node.nodeType === Node.TEXT_NODE && node.textContent.trim().length > 0,
        ) &&
        style.display.startsWith("inline"));
    if (inSentence) {
      continue;
    }
    if (
      element.matches("input[type='checkbox'], input[type='radio']") &&
      element.closest("label")
    ) {
      continue;
    }
    result.target.push({
      selector: describe(element),
      width: Math.round(rect.width),
      height: Math.round(rect.height),
      text: (element.textContent || element.getAttribute("aria-label") || "").trim().slice(0, 40),
    });
  }

  // Overlap: a text box outside an interactive control must not paint over a
  // visible button or input. A long unbreakable value (an id, a url, a path)
  // escapes its grid or flex track and runs under the neighbour. Only
  // elements on the same paint layer count: a popover or a dialog above the
  // page legally covers the text below it.
  const layerOf = (element) => {
    for (let node = element; node && node !== document.body; node = node.parentElement) {
      const style = getComputedStyle(node);
      const raised =
        style.position === "fixed" ||
        style.position === "absolute" ||
        style.position === "sticky";
      if (
        node.matches("[role='dialog'], [role='alertdialog'], [role='menu']") ||
        (raised && style.zIndex !== "auto")
      ) {
        return node;
      }
    }
    return document.body;
  };
  // Only the painted part of a rect can collide. A scroll container or the
  // viewport clips the rest, so text scrolled out of view is not a finding.
  const paintedRect = (element, rect) => {
    let left = 0;
    let top = 0;
    let right = window.innerWidth;
    let bottom = window.innerHeight;
    for (let node = element.parentElement; node; node = node.parentElement) {
      const style = getComputedStyle(node);
      if (style.overflowX === "visible" && style.overflowY === "visible") {
        continue;
      }
      const clip = node.getBoundingClientRect();
      left = Math.max(left, clip.left);
      top = Math.max(top, clip.top);
      right = Math.min(right, clip.right);
      bottom = Math.min(bottom, clip.bottom);
    }
    const painted = {
      left: Math.max(left, rect.left),
      top: Math.max(top, rect.top),
      right: Math.min(right, rect.right),
      bottom: Math.min(bottom, rect.bottom),
    };
    return painted.right - painted.left > 1 && painted.bottom - painted.top > 1
      ? painted
      : null;
  };
  const controls = [...interactive]
    .filter(visible)
    .map((element) => ({
      element,
      rect: paintedRect(element, element.getBoundingClientRect()),
      layer: layerOf(element),
    }))
    .filter((control) => control.rect);
  // The painted extent of the text, not the box: an unbreakable token
  // overflows its own box, and only the text range shows where the glyphs go.
  const range = document.createRange();
  const reported = new Set();
  const overlapWalker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let node = overlapWalker.nextNode(); node; node = overlapWalker.nextNode()) {
    const text = node.textContent.replace(/\s+/g, " ").trim();
    const box = node.parentElement;
    if (
      !text ||
      !box ||
      !visible(box) ||
      box.closest(
        "button, a[href], input, select, textarea, [role='button'], summary, script, style",
      )
    ) {
      continue;
    }
    range.selectNodeContents(node);
    const rects = [...range.getClientRects()].filter(
      (rect) => rect.width > 1 && rect.height > 1,
    );
    const layer = layerOf(box);
    for (const control of controls) {
      if (control.layer !== layer) {
        continue;
      }
      if (control.element.contains(box) || box.contains(control.element)) {
        continue;
      }
      const rect = rects
        .map((candidate) => paintedRect(box, candidate))
        .filter(Boolean)
        .find(
          (candidate) =>
            candidate.left < control.rect.right - 1 &&
            candidate.right > control.rect.left + 1 &&
            candidate.top < control.rect.bottom - 1 &&
            candidate.bottom > control.rect.top + 1,
        );
      if (!rect) {
        continue;
      }
      const key = `${box}|${control.element}`;
      if (reported.has(key)) {
        break;
      }
      reported.add(key);
      result.overlap.push({
        selector: describe(box),
        control: describe(control.element),
        text: text.slice(0, 80),
        controlText: (control.element.textContent || "").trim().slice(0, 40),
        rect: `${Math.round(rect.left)},${Math.round(rect.top)}..${Math.round(rect.right)},${Math.round(rect.bottom)}`,
        controlRect: `${Math.round(control.rect.left)},${Math.round(control.rect.top)}..${Math.round(control.rect.right)},${Math.round(control.rect.bottom)}`,
      });
      break;
    }
  }

  // Green text means the action. Quiet and secondary buttons stay neutral.
  const probe = document.createElement("span");
  probe.style.color = "var(--action-text)";
  document.body.append(probe);
  const actionText = getComputedStyle(probe).color;
  probe.remove();
  for (const button of document.querySelectorAll(
    ".button--quiet, .button--secondary",
  )) {
    if (!visible(button)) {
      continue;
    }
    if (getComputedStyle(button).color === actionText) {
      result.actionColor.push({
        selector: describe(button),
        text: button.textContent.trim().slice(0, 40),
      });
    }
  }

  // Status triple: icon and text on every status chip.
  for (const chip of document.querySelectorAll(".status-chip")) {
    if (!visible(chip)) {
      continue;
    }
    const missing = [];
    if (!chip.querySelector("svg")) {
      missing.push("icon");
    }
    if (chip.textContent.trim().length === 0) {
      missing.push("text");
    }
    if (missing.length > 0) {
      result.status.push({
        selector: describe(chip),
        text: chip.textContent.trim().slice(0, 40),
        missing: missing.join(" and "),
      });
    }
  }
  return result;
}

function contrastInPage() {
  const parse = (value) => {
    const match = value.match(/rgba?\(([^)]+)\)/);
    if (!match) {
      return null;
    }
    const parts = match[1].split(/[, /]+/).filter(Boolean).map(Number);
    if (parts.length < 3 || parts.some((part) => Number.isNaN(part))) {
      return null;
    }
    return {
      r: parts[0],
      g: parts[1],
      b: parts[2],
      a: parts.length > 3 ? parts[3] : 1,
    };
  };
  const over = (top, bottom) => {
    const a = top.a + bottom.a * (1 - top.a);
    if (a === 0) {
      return { r: 0, g: 0, b: 0, a: 0 };
    }
    return {
      r: (top.r * top.a + bottom.r * bottom.a * (1 - top.a)) / a,
      g: (top.g * top.a + bottom.g * bottom.a * (1 - top.a)) / a,
      b: (top.b * top.a + bottom.b * bottom.a * (1 - top.a)) / a,
      a,
    };
  };
  const channel = (value) => {
    const scaled = value / 255;
    return scaled <= 0.04045
      ? scaled / 12.92
      : ((scaled + 0.055) / 1.055) ** 2.4;
  };
  const luminance = (color) =>
    0.2126 * channel(color.r) +
    0.7152 * channel(color.g) +
    0.0722 * channel(color.b);
  const ratio = (left, right) => {
    const a = luminance(left);
    const b = luminance(right);
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  };
  const selector = (element) => {
    const tag = element.tagName.toLowerCase();
    const classes = [...element.classList]
      .filter((name) => name !== "visually-hidden")
      .slice(0, 2);
    return `${tag}${element.id ? `#${element.id}` : ""}${
      classes.length ? `.${classes.join(".")}` : ""
    }`;
  };
  const pageColor = () => {
    const html = parse(getComputedStyle(document.documentElement).backgroundColor);
    if (html && html.a > 0) {
      return over(html, { r: 255, g: 255, b: 255, a: 1 });
    }
    return { r: 255, g: 255, b: 255, a: 1 };
  };
  const background = (element) => {
    const layers = [];
    let node = element;
    while (node) {
      const style = getComputedStyle(node);
      if (style.backgroundImage !== "none") {
        return null;
      }
      const color = parse(style.backgroundColor);
      if (color && color.a > 0) {
        layers.push(color);
        if (color.a >= 1) {
          break;
        }
      }
      node = node.parentElement;
    }
    let result = pageColor();
    for (let index = layers.length - 1; index >= 0; index -= 1) {
      result = over(layers[index], result);
    }
    return result;
  };
  // Group opacity blends the whole control toward what is behind it, so the
  // ratio needs the backdrop under the highest opacity group, not the raw
  // tokens. Nested groups are folded into one product; the outermost group
  // owns the backdrop.
  const opacityGroup = (element) => {
    let opacity = 1;
    let group = null;
    let node = element;
    while (node) {
      const value = Number(getComputedStyle(node).opacity);
      if (Number.isFinite(value) && value < 1) {
        opacity *= Math.max(0, value);
        group = node;
      }
      node = node.parentElement;
    }
    return { opacity, group };
  };

  const results = [];
  let withText = 0;
  let skippedBackground = 0;
  const nodes = [...document.querySelectorAll("body *")];
  for (const element of nodes) {
    if (results.length >= 300) {
      break;
    }
    if (element.closest("[aria-hidden='true']")) {
      continue;
    }
    const style = getComputedStyle(element);
    if (
      style.display === "none" ||
      style.visibility === "hidden" ||
      Number(style.opacity) === 0
    ) {
      continue;
    }
    const rect = element.getBoundingClientRect();
    if (rect.width <= 1 || rect.height <= 1) {
      continue;
    }
    const text = [...element.childNodes]
      .filter((node) => node.nodeType === Node.TEXT_NODE)
      .map((node) => node.textContent.trim())
      .join(" ")
      .trim();
    if (text.length === 0) {
      continue;
    }
    withText += 1;
    const foreground = parse(style.color);
    const behind = background(element);
    if (!foreground || !behind) {
      skippedBackground += 1;
      continue;
    }
    const { opacity, group } = opacityGroup(element);
    const backdrop = opacity < 1
      ? background(group?.parentElement ?? element.parentElement)
      : null;
    if (opacity < 1 && !backdrop) {
      skippedBackground += 1;
      continue;
    }
    const size = Number.parseFloat(style.fontSize);
    const weight = Number.parseInt(style.fontWeight, 10) || 400;
    const required =
      size >= 24 || (size >= 18.66 && weight >= 700)
        ? 3.0
        : 4.5;
    const measured = opacity < 1
      ? window.__designContrast.contrastWithOpacity(
          foreground,
          behind,
          backdrop,
          opacity,
        )
      : window.__designContrast.contrastRatio(foreground, behind);
    if (measured + 0.01 < required) {
      results.push({
        selector: selector(element),
        text: text.slice(0, 60),
        ratio: measured.toFixed(2),
        required,
      });
    }
  }
  return { results, scanned: nodes.length, withText, skippedBackground };
}

// -------------------------------------------------------------- baseline

let baseline = { version: 1, entries: {} };
try {
  baseline = JSON.parse(await read(baselinePath));
} catch {
  baseline = { version: 1, entries: {} };
}

const locked = [];
const advisory = [];
for (const [key, finding] of [...findings.entries()].sort()) {
  if (ruleStatus(finding.rule) === "locked") {
    locked.push([key, finding]);
  } else {
    advisory.push([key, finding]);
  }
}

if (updateBaseline) {
  const entries = {};
  for (const [key, finding] of locked) {
    const previous = baseline.entries?.[key] ?? {};
    entries[key] = {
      count: finding.count,
      reason: previous.reason ?? "Initial design baseline",
      issue: previous.issue ?? baselineIssue,
      expires: previous.expires ?? null,
    };
  }
  await fs.mkdir(path.join(root, "design"), { recursive: true });
  await fs.writeFile(
    path.join(root, baselinePath),
    `${JSON.stringify(
      {
        version: 1,
        generatedAt: new Date().toISOString(),
        note: "Reviewed debt. Each entry needs a reason and an issue or an expiry.",
        entries,
      },
      null,
      2,
    )}\n`,
  );
  console.log(
    `design: baseline updated with ${Object.keys(entries).length} locked findings`,
  );
  process.exit(0);
}

const violations = [];
for (const [key, finding] of locked) {
  const entry = baseline.entries?.[key];
  if (!entry) {
    violations.push({
      key,
      finding,
      reason: "new finding",
    });
    continue;
  }
  if (entry.count !== undefined && finding.count > entry.count) {
    violations.push({
      key,
      finding,
      reason: `count ${finding.count} > baseline ${entry.count}`,
    });
  }
  const hasIssue = Boolean(entry.issue) && entry.issue !== "UNASSIGNED";
  if (!entry.reason || (!hasIssue && !entry.expires)) {
    violations.push({
      key,
      finding,
      reason: "baseline entry needs a reason and an issue or expiry",
    });
  }
  if (entry.expires && entry.expires < today) {
    violations.push({
      key,
      finding,
      reason: `baseline entry expired ${entry.expires}`,
    });
  }
}

const contrastShare =
  contrastTotals.withText === 0
    ? 0
    : contrastTotals.skipped / contrastTotals.withText;
console.log(
  `design: contrast coverage ${contrastTotals.withText - contrastTotals.skipped}/${contrastTotals.withText} text nodes measured, ${contrastTotals.skipped} skipped, ${(contrastShare * 100).toFixed(1)}% unmeasured`,
);
if (contrastShare > 0.1) {
  emit(
    "contrast-coverage",
    "totals",
    `contrast coverage ${(contrastShare * 100).toFixed(1)}% unmeasured (${contrastTotals.skipped} of ${contrastTotals.withText} text nodes skipped on a background image)`,
  );
}

const advisoryTotal = advisory.reduce((sum, [, finding]) => sum + finding.count, 0);
if (advisoryTotal > 0) {
  console.log(`design: ${advisoryTotal} advisory findings (not blocking)`);
  for (const [rule, count] of Object.entries(
    advisory.reduce((accumulator, [, finding]) => {
      accumulator[finding.rule] = (accumulator[finding.rule] ?? 0) + finding.count;
      return accumulator;
    }, {}),
  ).sort(([left], [right]) => left.localeCompare(right))) {
    console.log(`  advisory ${rule}: ${count}`);
  }
}

if (violations.length === 0) {
  console.log(
    `design: pass. ${locked.length} locked findings are covered by the baseline.`,
  );
  process.exit(0);
}

console.error(`design: fail. ${violations.length} locked design findings need action.`);
for (const violation of violations.slice(0, 60)) {
  console.error(`  [${violation.finding.rule}] ${violation.reason}`);
  console.error(`    ${violation.finding.sample}`);
  if (violation.finding.count > 1) {
    console.error(`    count ${violation.finding.count}`);
  }
}
if (violations.length > 60) {
  console.error(`  ... and ${violations.length - 60} more`);
}
console.error(
  "design: fix the finding, or run scripts/design-check.sh --update-baseline and review the diff. Baseline entries need a reason and an issue or expiry.",
);
process.exit(1);
