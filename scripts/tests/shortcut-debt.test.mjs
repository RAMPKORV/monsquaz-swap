import assert from "node:assert/strict";
import { test } from "node:test";
import {
  isScannedPath,
  parseShortcut,
  renderReport,
  scanText,
} from "../shortcut-debt.mjs";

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
  const { files, shortcuts } = {
    files: 2,
    shortcuts: scanText(
      "// shortcut: one event per database, upgrade when two events run at once\n",
      "crates/swap-db/src/lib.rs",
    ),
  };
  const report = renderReport({ files, shortcuts });
  assert.match(report, /Scanned 2 code file\(s\)\. Found 1 shortcut comment\(s\)\./);
  assert.match(report, /crates\/swap-db\/src\/lib\.rs:1/);
  assert.match(report, /one event per database/);
  assert.match(report, /\| — \|/);
});
