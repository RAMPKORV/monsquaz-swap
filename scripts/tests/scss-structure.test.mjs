// MSW-144: the stylesheet layout in docs/CSS_STANDARD.md. App.scss is the only
// entry point and holds @use lines; every partial is reachable, sits in a
// layout folder, and stays under 300 lines.
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = path.dirname(path.dirname(path.dirname(fileURLToPath(import.meta.url))));
const src = path.join(root, "ui/src");
const entry = path.join(src, "App.scss");

function scssFiles(directory = src) {
  return readdirSync(directory).flatMap((name) => {
    const full = path.join(directory, name);
    if (statSync(full).isDirectory()) return scssFiles(full);
    return name.endsWith(".scss") ? [full] : [];
  });
}

const uses = (file) =>
  [...readFileSync(file, "utf8").matchAll(/@use\s+"([^"]+)"/g)].map(
    (match) => match[1],
  );

test("App.css is gone and App.scss is an entry point of @use lines", () => {
  assert.equal(existsSync(path.join(src, "App.css")), false, "App.css still exists");
  const text = readFileSync(entry, "utf8");
  const body = text.replace(/\/\*[\s\S]*?\*\//g, "").trim();
  assert.equal(body.includes("{"), false, "App.scss holds a rule or a declaration");
  assert.ok(body.split("\n").every((line) => line.startsWith("@use ")));
});

test("every partial is reachable from App.scss, and a shared partial emits no CSS", () => {
  // A module of mixins, functions, and placeholders emits nothing, so several
  // partials can use it (docs/CSS_STANDARD.md). A partial that emits CSS is
  // loaded once, or its rules would appear twice in the cascade.
  const pure = (file) => {
    const text = readFileSync(file, "utf8")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/\/\/[^\n]*/g, "");
    const emits = /^(?:@mixin|@function|@if|@else|@each|@for|@use|@forward|%)/;
    return text.split("\n").every(
      (line) => !line.includes("{") || /^\s/.test(line) || emits.test(line.trim()),
    );
  };
  const seen = new Map();
  const walk = (file) => {
    for (const request of uses(file)) {
      // Built-in modules (sass:map) ship with the compiler.
      if (request.startsWith("sass:")) continue;
      // Sass resolves a partial relative to the file that uses it.
      const target = path.resolve(path.dirname(file), request);
      const name = path.basename(target).replace(/^_/, "");
      const resolved = target.endsWith(".scss")
        ? path.join(path.dirname(target), `${name}.scss`)
        : path.join(path.dirname(target), `_${name}.scss`);
      const count = (seen.get(resolved) ?? 0) + 1;
      seen.set(resolved, count);
      if (count === 1) {
        walk(resolved);
      } else {
        assert.ok(
          pure(resolved),
          `${path.relative(root, resolved)} is used ${count} times and emits CSS`,
        );
      }
    }
  };
  walk(entry);
  for (const file of scssFiles()) {
    assert.ok(
      file === entry || seen.has(file),
      `${path.relative(root, file)} is not reachable from App.scss`,
    );
  }
});

test("a partial is underscored, in a layout folder, and under 300 lines", () => {
  const folders = new Set([
    "styles",
    "base",
    "shell",
    "components",
    "views",
    "utilities",
  ]);
  for (const file of scssFiles()) {
    if (file === entry) continue;
    const relative = path.relative(src, file).replaceAll(path.sep, "/");
    const [folder, name] = relative.split("/");
    assert.ok(folders.has(folder), `${relative} is not in a layout folder`);
    assert.ok(name.startsWith("_"), `${relative} is not a partial`);
    const lines = readFileSync(file, "utf8").split("\n").length - 1;
    assert.ok(lines <= 300, `${relative} has ${lines} lines`);
  }
});

test("no partial imports or holds a second token block", () => {
  for (const file of scssFiles()) {
    const relative = path.relative(src, file).replaceAll(path.sep, "/");
    const text = readFileSync(file, "utf8");
    assert.equal(/@import\b/.test(text), false, `${relative} uses @import`);
    if (relative !== "styles/_tokens.scss") {
      assert.equal(
        /\[data-theme=/.test(text),
        false,
        `${relative} holds a theme block`,
      );
    }
  }
});
