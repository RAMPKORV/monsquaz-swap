// MSW-176: the copy catalog in specs/tla/SwapGuidance.tla must match the
// code. The test reads the Catalog and HostViews entries and checks:
// - `says` is a literal part of the file `src`;
// - the buttons that the production `deliver` arm for `via` sends equal the
//   button actions of the entry;
// - `send_file` is in the entries whose text asks for it, and no text names
//   a slash command (D-086);
// - a host text with "Nothing needs you" announces no task, and a host text
//   for a task does not say it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (path) => readFileSync(join(root, path), "utf8");
const model = read("specs/tla/SwapGuidance.tla");

/** Parse `name |-> [field |-> value, ...]` lines between `<block> ==` and the next blank line. */
export function parseBlock(text, block) {
  const start = text.indexOf(`${block} ==`);
  assert.ok(start >= 0, `${block} is not in the model`);
  const body = text.slice(start, text.indexOf("\n\n", start));
  const entries = {};
  for (const match of body.matchAll(/(\w+)\s*\|->\s*\[(task[^\]]*)\]/g)) {
    const fields = {};
    for (const field of match[2].matchAll(/(\w+) \|-> ("[^"]*"|\{[^}]*\})/g)) {
      const value = field[2];
      fields[field[1]] = value.startsWith("{")
        ? [...value.matchAll(/"([^"]*)"/g)].map((item) => item[1])
        : value.slice(1, -1);
    }
    entries[match[1]] = fields;
  }
  return entries;
}

const BUTTON_ACTIONS = new Set([
  "claim",
  "skip",
  "offer_help",
  "leave",
  "extend",
  "restore_ok",
  "restore_no",
]);
const BUTTON_HELPERS = {
  "offer_buttons(": ["claim", "skip", "offer_help", "leave"],
  // prompt_buttons carries the PromptAction buttons (Extend, which asks first)
  // and Leave.
  "prompt_buttons(": ["extend", "leave"],
  "restore_buttons(": ["restore_ok", "restore_no"],
  "leave_button(": ["leave"],
  // The claimed track file carries Leave with its sealed token (D-090).
  "evidence_button_with(": ["leave"],
};

/** The button actions that the production `deliver` sends for one variant. */
export function deliverButtons(source, variant) {
  if (variant === "Direct") return [];
  const start = source.indexOf("async fn deliver(");
  assert.ok(start >= 0, "deliver is not in delivery.rs");
  const body = source.slice(start, source.indexOf("\n}\n", start));
  const arms = body.split(/\n {8}(?=PendingDelivery::|\| PendingDelivery::)/);
  const arm = arms.find((text) => new RegExp(`PendingDelivery::${variant}\\b`).test(text));
  assert.ok(arm, `deliver has no arm for ${variant}`);
  // A shared arm (`A {..} | B {..} => body`) has its body in a later chunk:
  // join the chunks up to the first one with `=>`.
  const index = arms.indexOf(arm);
  const end = arms.findIndex((chunk, i) => i >= index && chunk.includes("=>"));
  const text = arms.slice(index, end + 1).join("\n");
  const actions = new Set();
  for (const [helper, list] of Object.entries(BUTTON_HELPERS)) {
    if (text.includes(helper)) list.forEach((action) => actions.add(action));
  }
  return [...actions].sort();
}

const catalog = parseBlock(model, "Catalog");
const views = parseBlock(model, "HostViews");

test("the model has the catalog and the host views", () => {
  assert.ok(Object.keys(catalog).length >= 10);
  assert.ok(Object.keys(views).length >= 6);
});

test("every participant message with a task matches the code", () => {
  const delivery = read("crates/swap-engine/src/delivery.rs");
  for (const [name, entry] of Object.entries(catalog)) {
    if (entry.task === "none") continue;
    for (const field of ["says", "src", "via"]) {
      assert.ok(entry[field], `${name} has no ${field}`);
    }
    assert.ok(read(entry.src).includes(entry.says), `${name}: "${entry.says}" is not in ${entry.src}`);
    const modelButtons = entry.actions.filter((action) => BUTTON_ACTIONS.has(action)).sort();
    assert.deepEqual(modelButtons, deliverButtons(delivery, entry.via), `${name}: buttons differ from deliver`);
    assert.equal(entry.actions.includes("send_file"), /\bsend\b/i.test(entry.says), `${name}: send_file`);
    // D-086: an action is a button or the file reply, never a slash command.
    assert.ok(!entry.says.includes("/swap"), `${name}: names a slash command`);
  }
});

test("every host view matches the code and announces its task", () => {
  for (const [name, entry] of Object.entries(views)) {
    assert.ok(read(entry.src).includes(entry.says), `${name}: "${entry.says}" is not in ${entry.src}`);
    assert.equal(
      entry.says.includes("Nothing needs you"),
      entry.task === "none",
      `${name}: a task view must not say "Nothing needs you", and a quiet view must`,
    );
  }
  const phase = read("ui/src/views/mission/phase.ts");
  for (const line of phase.matchAll(/"Nothing needs you\.[^"`]*|`Nothing needs you\.[^`]*`/g)) {
    assert.ok(
      !/ready when you are|can open/.test(line[0]),
      `phase.ts says "Nothing needs you" for an expected host task: ${line[0]}`,
    );
  }
});

test("the drift check fails on a changed button or text", () => {
  const delivery = read("crates/swap-engine/src/delivery.rs");
  const start = delivery.indexOf("async fn deliver(");
  const broken =
    delivery.slice(0, start) +
    delivery.slice(start).replace(/(PendingDelivery::Restore \{[\s\S]*?)restore_buttons\(/, "$1leave_button(");
  assert.notDeepEqual(deliverButtons(broken, "Restore"), deliverButtons(delivery, "Restore"));
  assert.deepEqual(deliverButtons(delivery, "Offer"), [
    "claim",
    "leave",
    "offer_help",
    "skip",
  ]);
  assert.deepEqual(deliverButtons(delivery, "Dm"), []);
});
