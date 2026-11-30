#!/usr/bin/env node
// The design matrix may only show states the engine produces.
//
// `scripts/ui-fixtures.sh --check` proves the committed JSON still matches the
// engine. This check proves the UI cannot ask for a state that has no engine
// fixture: every scenario in `Scenario` has a fixture mapping, every mapping
// names a committed file, every file backs a scenario, and every `state=` in
// the capture matrix names a real scenario. A typo used to fall back to the
// `active` fixture and screenshot a state the scenario never showed.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const root = new URL("..", import.meta.url).pathname;
const read = (path) => readFileSync(join(root, path), "utf8");

const types = read("ui/src/types.ts");
const demo = read("ui/src/data/demo.ts");
const capture = read("docs/ui/capture.sh");

const union = types.match(/export type Scenario =([\s\S]*?);/);
if (!union) {
  console.error("fixtures: cannot find the Scenario union in ui/src/types.ts");
  process.exit(1);
}
const scenarios = new Set(
  [...union[1].matchAll(/"([^"]+)"/g)].map((match) => match[1]),
);

const table = demo.match(
  /const scenarioFixture: Record<Scenario, string> = \{([\s\S]*?)\n\};/,
);
if (!table) {
  console.error("fixtures: cannot find scenarioFixture in ui/src/data/demo.ts");
  process.exit(1);
}
const mapped = new Map();
for (const match of table[1].matchAll(/^\s*(?:"([^"]+)"|(\w+)):\s*"([^"]+)",/gm)) {
  mapped.set(match[1] ?? match[2], match[3]);
}

const files = new Set(
  readdirSync(join(root, "ui/src/data/fixtures"))
    .filter((name) => name.endsWith(".json"))
    .map((name) => name.slice(0, -5)),
);

const problems = [];
for (const scenario of scenarios) {
  if (!mapped.has(scenario)) {
    problems.push(`scenario "${scenario}" has no fixture mapping`);
  }
}
for (const [scenario, fixture] of mapped) {
  if (!files.has(fixture)) {
    problems.push(`scenario "${scenario}" maps to missing fixture "${fixture}.json"`);
  }
}
const used = new Set(mapped.values());
for (const fixture of files) {
  if (!used.has(fixture)) {
    problems.push(`fixture "${fixture}.json" backs no scenario`);
  }
}

const captured = [
  ...capture.matchAll(/^(?:pw)?shot\s+\S+\s+"[^"]*\bstate=([^&\s"]+)/gm),
].map((match) => decodeURIComponent(match[1]));
for (const state of new Set(captured)) {
  if (!scenarios.has(state)) {
    problems.push(`capture matrix uses state "${state}", which is not a scenario`);
  }
}

if (problems.length > 0) {
  console.error("fixtures: the demo states and the engine fixtures disagree:");
  for (const problem of problems) {
    console.error(`  ${problem}`);
  }
  console.error("Add the state to the generator, or remove it from the matrix.");
  process.exit(1);
}
console.log(
  `fixtures: ${scenarios.size} scenarios, ${files.size} fixtures, ${new Set(captured).size} matrix states agree`,
);
