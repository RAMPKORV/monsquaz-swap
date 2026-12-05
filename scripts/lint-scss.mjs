// Stylelint gate with a baseline (MSW-144).
//
// The split moved rules verbatim, so the stylesheet already contained the
// structural findings that the new rules detect. ui/stylelint-baseline.json
// records those, keyed by file, rule, and message, with a dated reason. This
// gate fails on a finding that is not in the baseline, and it reports a stale
// entry so the baseline shrinks as the batches fix the debt.
//
//   node scripts/lint-scss.mjs            check
//   node scripts/lint-scss.mjs --update    rewrite the baseline
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const ui = path.join(root, "ui");
const baselineFile = path.join(ui, "stylelint-baseline.json");
const SEP = "\u0000";
const key = (warning) => [warning.file, warning.rule, warning.text].join(SEP);

async function stylelint() {
  const require = createRequire(path.join(ui, "package.json"));
  const resolved = require.resolve("stylelint");
  return (await import(pathToFileURL(resolved).href)).default;
}

// Ban the legacy viewport unit. `100vh` ignores mobile browser chrome and
// scrollbars, which is what made the interface jump on a theme change. Use
// `100dvh`, `100svh`, or `100lvh` instead, or a token.
const viewportFindings = [];
for (const file of readdirSync(path.join(ui, "src"), { recursive: true })) {
  if (!file.endsWith(".scss")) continue;
  const lines = readFileSync(path.join(ui, "src", file), "utf8").split("\n");
  lines.forEach((line, index) => {
    if (/(?<!100[dsl])100vh\b/.test(line)) {
      viewportFindings.push(`${file}:${index + 1}: ${line.trim()}`);
    }
  });
}
if (viewportFindings.length > 0) {
  console.error("lint-scss: raw 100vh is banned; use 100dvh/100svh/100lvh:");
  for (const finding of viewportFindings) console.error(`  ${finding}`);
  process.exit(1);
}

const api = await stylelint();
const result = await api.lint({
  files: "src/**/*.scss",
  cwd: ui,
  formatter: "json",
  reportNeedlessDisables: true,
  reportInvalidScopeDisables: true,
  reportDescriptionlessDisables: true,
});

const warnings = [];
for (const file of result.results) {
  for (const warning of file.warnings) {
    warnings.push({
      file: path.relative(path.join(ui, "src"), file.source).replaceAll(path.sep, "/"),
      line: warning.line,
      rule: warning.rule,
      severity: warning.severity,
      text: warning.text.replace(/\s*\((?:[\w-]+\/)?[\w-]+\)$/, ""),
    });
  }
}

// A literal that must stay off the token scale carries a reason on its line:
//   padding-right: 40px; // token-exempt: clearance for the row menu
// The strict-token finding on that line is not a finding. Any other rule on
// that line still reports, and a bare marker without a reason does not count.
const exempt = /\/\/\s*token-exempt:\s*(\S.{4,})$/;
const exemptions = [];
const kept = [];
for (const warning of warnings) {
  if (warning.rule !== "scale-unlimited/declaration-strict-value") {
    kept.push(warning);
    continue;
  }
  const source = readFileSync(path.join(ui, "src", warning.file), "utf8");
  const line = source.split("\n")[warning.line - 1] ?? "";
  const match = line.match(exempt);
  if (match) {
    exemptions.push(`${warning.file}:${warning.line} ${warning.text}`);
    continue;
  }
  kept.push(warning);
}
warnings.length = 0;
warnings.push(...kept);

const failing = warnings.filter((warning) => warning.severity === "error");
const advisory = warnings.filter((warning) => warning.severity !== "error");

if (process.argv.includes("--update")) {
  const counts = new Map();
  for (const warning of failing) {
    const id = key(warning);
    counts.set(id, (counts.get(id) ?? 0) + 1);
  }
  const entries = [...counts]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([id, count]) => {
      const [file, rule, text] = id.split(SEP);
      return { file, rule, text, count };
    });
  const baseline = {
    reason:
      "Pre-existing findings when MSW-144 split App.css into partials " +
      "(2026-11-30). The split moves rules verbatim and must not reformat. " +
      "Remove an entry when a later change fixes it.",
    entries,
  };
  writeFileSync(baselineFile, `${JSON.stringify(baseline, null, 2)}\n`);
  console.log(`lint-scss: baseline written with ${entries.length} entries`);
  process.exit(0);
}

const baseline = JSON.parse(readFileSync(baselineFile, "utf8"));
const allowed = new Map();
for (const entry of baseline.entries) {
  allowed.set([entry.file, entry.rule, entry.text].join(SEP), entry.count);
}

const fresh = [];
for (const warning of failing) {
  const id = key(warning);
  const left = allowed.get(id) ?? 0;
  if (left > 0) {
    allowed.set(id, left - 1);
  } else {
    fresh.push(warning);
  }
}

const stale = [...allowed].filter(([, left]) => left > 0);

for (const warning of advisory) {
  console.log(
    `advisory ${warning.file}:${warning.line} ${warning.rule} ${warning.text}`,
  );
}
for (const warning of fresh) {
  console.log(`new ${warning.file}:${warning.line} ${warning.rule} ${warning.text}`);
}
for (const [id, left] of stale) {
  console.log(`stale (x${left}) ${id.split(SEP).slice(0, 2).join(" ")}`);
}

console.log(
  `lint-scss: ${failing.length - fresh.length} baselined, ` +
    `${fresh.length} new, ${advisory.length} advisory, ${stale.length} stale`,
);
if (fresh.length > 0) process.exit(1);
