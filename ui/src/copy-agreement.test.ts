// MSW-176 (D-079): the host copy catalog must agree with the guidance model,
// the client commands, and the message catalog.
//
// - Every state in specs/tla/SwapGuidance.tla has one catalog entry, and no
//   catalog entry names a state that the model does not have. A new card
//   without its entry fails this test.
// - A state with an expected task has one primary action, and the action is
//   one of the actions that the model's view offers.
// - A quiet state has no primary action. It says so.
// - Every primary names an exported command in data/client.ts.
// - Every key resolves in i18n.ts. The catalog holds no words of its own.
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { copyCatalog } from "./copy";
import { messageText } from "./i18n";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (path: string) => readFileSync(join(root, path), "utf8");

type View = { task: string; actions: string[] };

/** The HostViews block of the model: state name -> task and offered actions. */
export function hostViews(model: string): Record<string, View> {
  const start = model.indexOf("HostViews ==");
  expect(start, "HostViews is not in the model").toBeGreaterThan(-1);
  const body = model.slice(start, model.indexOf("\n\n", start));
  const views: Record<string, View> = {};
  for (const entry of body.matchAll(/(\w+)\s*\|->\s*\[([^\]]*)\]/g)) {
    const task = /task \|-> "([^"]*)"/.exec(entry[2])?.[1] ?? "";
    const listed = /actions \|-> \{([^}]*)\}/.exec(entry[2])?.[1] ?? "";
    const actions = [...listed.matchAll(/"([^"]*)"/g)].map((item) => item[1]);
    views[entry[1]] = { task, actions };
  }
  return views;
}

/** The top-level function names that data/client.ts exports. */
export function clientCommands(source: string): Set<string> {
  return new Set(
    [...source.matchAll(/export\s+(?:async\s+)?function\s+(\w+)/g)].map((item) => item[1]),
  );
}

const views = hostViews(read("specs/tla/SwapGuidance.tla"));
const commands = clientCommands(read("ui/src/data/client.ts"));
const entries = new Map(copyCatalog.map((entry) => [entry.state, entry]));

describe("copy catalog agreement (MSW-176)", () => {
  it("has one entry for every host state, and no other state", () => {
    expect([...entries.keys()].sort()).toEqual(Object.keys(views).sort());
  });

  it("names one primary action exactly when the model expects a task", () => {
    for (const [state, view] of Object.entries(views)) {
      const entry = entries.get(state);
      expect(entry, `${state} has no catalog entry`).toBeDefined();
      if (view.task === "none") {
        expect(entry?.nextAction, `${state} is quiet and needs no action`).toBeNull();
        continue;
      }
      expect(entry?.nextAction, `${state} needs its next action`).toBeTruthy();
      expect(
        view.actions,
        `${state}: ${entry?.nextAction?.action} is not offered by the model`,
      ).toContain(entry?.nextAction?.action);
    }
  });

  it("names a command that data/client.ts exports", () => {
    for (const entry of copyCatalog) {
      if (!entry.nextAction) continue;
      expect(
        commands,
        `${entry.state}: data/client.ts does not export ${entry.nextAction.command}`,
      ).toContain(entry.nextAction.command);
    }
  });

  it("keeps every word in the message catalog", () => {
    for (const entry of copyCatalog) {
      expect(messageText(entry.messageKey), entry.messageKey).not.toBe("");
      if (!entry.nextAction) continue;
      expect(messageText(entry.nextAction.labelKey), entry.nextAction.labelKey).not.toBe("");
      expect(messageText(entry.nextAction.changeKey), entry.nextAction.changeKey).not.toBe("");
    }
  });

  it("never gives a state two primaries", () => {
    const seen = new Set<string>();
    for (const entry of copyCatalog) {
      expect(seen.has(entry.state), `${entry.state} appears twice`).toBe(false);
      seen.add(entry.state);
      expect(Array.isArray(entry.nextAction)).toBe(false);
    }
  });
});
