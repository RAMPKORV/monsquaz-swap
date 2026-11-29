import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  collectShortcuts,
  isScannedPath,
  parseShortcut,
  renderReport,
  scanText,
} from "../shortcut-debt.mjs";

const SCRIPT = fileURLToPath(new URL("../shortcut-debt.mjs", import.meta.url));

function tempDir(t) {
  const dir = mkdtempSync(join(tmpdir(), "shortcut-debt-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function writeFile(dir, path, text) {
  const full = join(dir, path);
  mkdirSync(dirname(full), { recursive: true });
  writeFileSync(full, text);
}

function cliRepo(t) {
  const dir = tempDir(t);
  mkdirSync(join(dir, "scripts"), { recursive: true });
  copyFileSync(SCRIPT, join(dir, "scripts", "shortcut-debt.mjs"));
  return dir;
}

function runCli(dir, ...args) {
  return spawnSync(
    process.execPath,
    [join(dir, "scripts", "shortcut-debt.mjs"), ...args],
    { encoding: "utf8" },
  );
}

test("a valid shortcut has a limit, a trigger, and a tracker key", () => {
  const [shortcut] = scanText(
    "// shortcut: one event per database, upgrade when two events run at once (MSW-143)\n",
    "crates/swap-db/src/lib.rs",
  );
  assert.equal(shortcut.valid, true);
  assert.equal(shortcut.line, 1);
  assert.equal(shortcut.limit, "one event per database");
  assert.equal(shortcut.trigger, "upgrade when two events run at once (MSW-143)");
  assert.equal(shortcut.tracker, "MSW-143");
});

test("a shortcut without a comma is malformed", () => {
  assert.equal(parseShortcut("keep the in-memory cache").valid, false);
  const reason = parseShortcut("keep the in-memory cache").reason;
  assert.match(reason, /upgrade trigger/);
});

test("a shortcut with an empty trigger is malformed", () => {
  assert.equal(parseShortcut("keep the in-memory cache,").valid, false);
});

test("a shortcut with a vague trigger is malformed", () => {
  for (const trigger of ["later", "TODO", "if needed", "..."]) {
    assert.equal(parseShortcut(`one event, ${trigger}`).valid, false, trigger);
  }
});

test("a block comment shortcut is found", () => {
  const [shortcut] = scanText("/* shortcut: one host, upgrade when two hosts connect */\n", "ui/src/x.ts");
  assert.equal(shortcut.valid, true);
  assert.equal(shortcut.limit, "one host");
});

test("docs and generated trees are not scanned", () => {
  assert.equal(isScannedPath("crates/swap-core/src/lib.rs"), true);
  assert.equal(isScannedPath("ui/src/App.tsx"), true);
  assert.equal(isScannedPath("docs/SIMPLICITY.md"), false);
  assert.equal(isScannedPath("docs/generated/SHORTCUT_DEBT.md"), false);
  assert.equal(isScannedPath("examples/demo.rs"), false);
  assert.equal(isScannedPath("node_modules/pkg/index.js"), false);
  assert.equal(isScannedPath("ui/dist/assets/app.js"), false);
});

test("the report lists the file, line, text, and tracker", () => {
  const shortcuts = scanText(
    "// shortcut: one event per database, upgrade when two events run at once\n",
    "crates/swap-db/src/lib.rs",
  );
  const report = renderReport(shortcuts);
  assert.match(report, /Found 1 shortcut comment\(s\)\./);
  assert.match(report, /crates\/swap-db\/src\/lib\.rs:1/);
  assert.match(report, /one event per database/);
  assert.match(report, /\| — \|/);
});

test("collectShortcuts walks the tree in sorted order and skips ignored dirs", (t) => {
  const dir = tempDir(t);
  writeFile(dir, "src/b.ts", "// shortcut: second limit, upgrade when b happens\n");
  writeFile(dir, "src/a.rs", "// shortcut: first limit, upgrade when a happens (MSW-143)\n");
  writeFile(dir, "node_modules/pkg/index.js", "// shortcut: ignored, upgrade never\n");
  writeFile(dir, "dist/app.js", "// shortcut: ignored, upgrade never\n");

  const scan = collectShortcuts(dir);
  assert.equal(scan.files, 2);
  assert.deepEqual(scan.shortcuts.map((shortcut) => shortcut.file), [
    "src/a.rs",
    "src/b.ts",
  ]);
  assert.equal(scan.shortcuts[0].line, 1);
  assert.equal(scan.shortcuts[0].tracker, "MSW-143");
});

test("--check fails on a malformed shortcut", (t) => {
  const dir = cliRepo(t);
  writeFile(dir, "src/a.rs", "// shortcut: keep the in-memory cache\n");

  const result = runCli(dir, "--check");
  assert.equal(result.status, 1);
  assert.match(result.stderr, /src\/a\.rs:1: missing upgrade trigger/);
});

test("--check fails on a stale report and passes after a write", (t) => {
  const dir = cliRepo(t);
  writeFile(
    dir,
    "src/a.rs",
    "// shortcut: one event per database, upgrade when two events run (MSW-143)\n",
  );
  writeFile(dir, "docs/generated/SHORTCUT_DEBT.md", "# stale\n");

  const stale = runCli(dir, "--check");
  assert.equal(stale.status, 1);
  assert.match(stale.stderr, /stale docs\/generated\/SHORTCUT_DEBT\.md/);

  const write = runCli(dir);
  assert.equal(write.status, 0);

  const fresh = runCli(dir, "--check");
  assert.equal(fresh.status, 0);
  assert.match(fresh.stdout, /shortcut-debt: OK \(1 shortcut\(s\)/);
});

test("--check fails when the report is missing", (t) => {
  const dir = cliRepo(t);
  writeFile(dir, "src/a.rs", "// shortcut: one host, upgrade when two hosts connect\n");

  const result = runCli(dir, "--check");
  assert.equal(result.status, 1);
  assert.match(result.stderr, /missing docs\/generated\/SHORTCUT_DEBT\.md/);
});
