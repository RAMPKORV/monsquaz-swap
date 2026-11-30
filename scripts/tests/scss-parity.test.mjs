// MSW-144: the SCSS split must not change the CSS it emits.
//
// Compile ui/src/App.scss, normalise it (comments, whitespace, and punctuation
// spacing removed), and compare it with the stylesheet on the base ref
// (ui/src/App.css) after the same normalisation. The emitted order must be
// identical: a moved rule, a changed declaration, or a reordered media query
// fails the comparison.
//
// Sass does not rewrite a relative url(). Vite resolves one against the file
// that declares it, so a moved partial points at the asset relative to itself
// (`../assets/fonts/...`). Normalise both sides back to the entry directory
// before comparing. Only base/_fonts.scss holds a url today.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import test from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = path.dirname(path.dirname(path.dirname(fileURLToPath(import.meta.url))));

async function sassCompile(file) {
  const require = createRequire(path.join(root, "ui/package.json"));
  const resolved = require.resolve("sass-embedded");
  const { compileAsync } = await import(pathToFileURL(resolved).href);
  const result = await compileAsync(file, { style: "expanded" });
  return result.css;
}

export function normalize(css, fromDir = ".") {
  return css
    .replace(/url\((["']?)([^"')]+)\1\)/g, (match, _quote, url) => {
      if (/^(data:|https?:|\/)/.test(url)) return match;
      return `url("${path.posix.normalize(path.posix.join(fromDir, url))}")`;
    })
    .replace(/\/\*[\s\S]*?\*\//g, " ")
    .replace(/\s+/g, " ")
    .replace(/\s*([{}:;,>+~])\s*/g, "$1")
    .trim();
}

function baseCss(ref) {
  for (const candidate of [ref, `origin/${ref}`]) {
    try {
      return execFileSync("git", ["show", `${candidate}:ui/src/App.css`], {
        cwd: root,
        encoding: "utf8",
        stdio: ["ignore", "pipe", "ignore"],
      });
    } catch {
      // Try the next candidate.
    }
  }
  return null;
}

function firstDifference(expected, actual) {
  if (expected === actual) return "";
  const limit = Math.min(expected.length, actual.length);
  let at = 0;
  while (at < limit && expected[at] === actual[at]) at += 1;
  const from = Math.max(0, at - 120);
  return [
    `first difference at character ${at}`,
    `base:   ...${expected.slice(from, at + 120)}`,
    `scss:   ...${actual.slice(from, at + 120)}`,
  ].join("\n");
}

test("the split emits the same CSS as the stylesheet it replaces", async (t) => {
  if (!existsSync(path.join(root, "ui/node_modules/sass-embedded/package.json"))) {
    t.skip("ui dependencies are not installed");
    return;
  }
  const base = process.env.SCSS_PARITY_BASE ?? "origin/main";
  const css = baseCss(base);
  if (css === null) {
    t.skip(`${base} has no ui/src/App.css to compare against`);
    return;
  }

  const target = path.join(root, "target");
  mkdirSync(target, { recursive: true });
  const dir = mkdtempSync(path.join(target, "scss-parity-"));
  const baseFile = path.join(dir, "base.css");
  writeFileSync(baseFile, css);

  const before = normalize(await sassCompile(baseFile), ".");
  const after = normalize(await sassCompile(path.join(root, "ui/src/App.scss")), "base");

  assert.notEqual(after.length, 0, "the SCSS compiled to nothing");
  t.diagnostic(`normalised length: ${after.length}`);
  const difference = firstDifference(before, after);
  assert.equal(difference, "", `the emitted CSS changed\n${difference}`);
});
