#!/usr/bin/env node
// Keep the committed screenshot matrix equal to the captures that
// docs/ui/capture.sh produces. Orphan images show the superseded UI.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const root = new URL("..", import.meta.url).pathname;
const capture = readFileSync(join(root, "docs/ui/capture.sh"), "utf8");
const names = new Set(
  [...capture.matchAll(/^shot\s+(\S+)/gm)].map((match) => match[1]),
);
const files = readdirSync(join(root, "docs/ui/screens"))
  .filter((name) => name.endsWith(".png"))
  .map((name) => name.slice(0, -4));

const orphans = files.filter((name) => !names.has(name)).sort();
const missing = [...names].filter((name) => !files.includes(name)).sort();

if (orphans.length > 0) {
  console.error("screenshots: orphan images not produced by capture.sh:");
  for (const name of orphans) {
    console.error(`  docs/ui/screens/${name}.png`);
  }
  console.error("Delete them or add the capture to docs/ui/capture.sh.");
}
if (missing.length > 0) {
  console.error("screenshots: captures without a committed image:");
  for (const name of missing) {
    console.error(`  ${name}`);
  }
  console.error("Run docs/ui/capture.sh and commit the result.");
}
if (orphans.length > 0 || missing.length > 0) {
  process.exit(1);
}
console.log(`screenshots: ${files.length} images match capture.sh`);
