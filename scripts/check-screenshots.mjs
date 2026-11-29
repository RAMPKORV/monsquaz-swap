#!/usr/bin/env node
// Keep the committed screenshot matrix equal to the captures that
// docs/ui/capture.sh produces. Orphan images show the superseded UI.
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const root = new URL("..", import.meta.url).pathname;
const capture = readFileSync(join(root, "docs/ui/capture.sh"), "utf8");
const names = new Set(
  [...capture.matchAll(/^(?:pw)?shot\s+(\S+)/gm)].map((match) => match[1]),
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
// Two different state names must not produce the same image: that means a
// fixture or query does not reach the state it names. An exception needs a
// reason in docs/ui/screens-same.json ({ "a|b": "reason" }, names sorted).
const allowFile = join(root, "docs/ui/screens-same.json");
const sameAllowed = existsSync(allowFile) ? JSON.parse(readFileSync(allowFile, "utf8")) : {};
const byHash = new Map();
for (const name of files) {
  const hash = createHash("sha256")
    .update(readFileSync(join(root, "docs/ui/screens", `${name}.png`)))
    .digest("hex");
  byHash.set(hash, [...(byHash.get(hash) ?? []), name]);
}
const duplicates = [];
for (const names of byHash.values()) {
  const sorted = [...names].sort();
  for (let i = 0; i < sorted.length; i += 1) {
    for (let j = i + 1; j < sorted.length; j += 1) {
      const key = `${sorted[i]}|${sorted[j]}`;
      if (!sameAllowed[key]) duplicates.push(key);
    }
  }
}
if (duplicates.length > 0) {
  console.error("screenshots: different states render the same image:");
  for (const key of duplicates) {
    console.error(`  ${key.replace("|", " = ")}`);
  }
  console.error("Make each state render its own UI, or add a reason to docs/ui/screens-same.json.");
}
if (orphans.length > 0 || missing.length > 0 || duplicates.length > 0) {
  process.exit(1);
}
console.log(`screenshots: ${files.length} images match capture.sh`);
