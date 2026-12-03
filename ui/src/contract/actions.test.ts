// MSW-141 (D-079): the typed action registry is what the views read.
//
// - Every primary or dangerous button in the pilot views names a registered
//   action, or a passive primary with a recorded reason. A new primary fails
//   here.
// - Every registered action is a literal `actionId` somewhere, or a guidance
//   action that the first-run card resolves through `guidanceActionId`.
// - Every registered action names a command that data/client.ts exports.
// - Every consequence key resolves in the message catalog.
// - An expression `actionId` is allowed only in a file that records why.
// - The files that still wait for their flow keep their pinned primary count.
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { messageText } from "../i18n";
import {
  actions,
  componentViews,
  dynamicPrimaries,
  guidanceActions,
  isPassive,
  isRegistered,
  passivePrimaries,
  pendingPrimaries,
  scannedViews,
} from "./actions";
import { scanPrimaries } from "./scan";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (file: string) => readFileSync(join(ui, "src", file), "utf8");

/** The top-level function names that data/client.ts exports. */
function clientCommands(source: string): Set<string> {
  return new Set(
    [...source.matchAll(/export\s+(?:async\s+)?function\s+(\w+)/g)].map((match) => match[1]!),
  );
}

const commands = clientCommands(read("data/client.ts"));
const primaries = scannedViews.flatMap((file) =>
  scanPrimaries(read(file)).map((primary) => ({ file, ...primary })),
);

describe("action registry (MSW-141)", () => {
  it("registers every primary that a pilot view renders", () => {
    for (const primary of primaries) {
      const where = `${primary.file}:${primary.line}`;
      if (primary.dynamic) {
        expect(
          dynamicPrimaries.some((entry) => entry.file === primary.file),
          `${where} resolves its action id from an expression with no recorded reason`,
        ).toBe(true);
        continue;
      }
      expect(primary.action, `${where} renders a primary with no actionId`).not.toBeNull();
      expect(
        isRegistered(primary.action!) || isPassive(primary.action!),
        `${where} renders the unregistered primary "${primary.action}"`,
      ).toBe(true);
    }
  });

  it("renders every registered action in its own view", () => {
    const literals = new Set(primaries.map((primary) => primary.action).filter(Boolean));
    // An expression names its ids as string literals. Those count as rendered.
    for (const file of [...scannedViews, ...componentViews]) {
      for (const match of read(file).matchAll(/actionId=\{([^}]*)\}/g)) {
        for (const literal of match[1]!.matchAll(/"([^"]+)"/g)) literals.add(literal[1]!);
      }
      // A view's component names the id as a plain attribute.
      for (const match of read(file).matchAll(/actionId="([^"]+)"/g)) literals.add(match[1]!);
    }
    const guidance = new Set(Object.values(guidanceActions));
    for (const action of actions) {
      expect(
        literals.has(action.id) || guidance.has(action.id),
        `"${action.id}" is registered but no view renders it`,
      ).toBe(true);
    }
  });

  it("names a command that data/client.ts exports", () => {
    for (const action of actions) {
      expect(
        commands,
        `"${action.id}": data/client.ts does not export ${action.command}`,
      ).toContain(action.command);
    }
  });

  it("names a consequence that the message catalog resolves", () => {
    for (const action of actions) {
      expect(messageText(action.consequenceKey), action.id).not.toBe("");
    }
  });

  it("names every passive primary that its file renders", () => {
    for (const passive of passivePrimaries) {
      const found = primaries.some(
        (primary) => primary.file === passive.file && primary.action === passive.action,
      );
      expect(found, `${passive.action} is recorded in ${passive.file} but not rendered`).toBe(true);
      expect(isRegistered(passive.action), `${passive.action} is passive and registered`).toBe(
        false,
      );
    }
  });

  it("names every action once", () => {
    const ids = actions.map((action) => action.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  // D-098: a defaulted duration without a menu of alternatives cannot ship.
  it("gives every duration default a menu of alternatives", () => {
    for (const action of actions) {
      if (action.durationDefault === undefined) {
        continue;
      }
      expect(
        action.alternatives?.length ?? 0,
        `"${action.id}" defaults ${action.durationDefault} hours with no alternatives (D-098)`,
      ).toBeGreaterThan(0);
      expect(
        action.alternatives,
        `"${action.id}" does not offer its own default ${action.durationDefault} hours`,
      ).toContain(action.durationDefault);
    }
  });

  // The free field of the split button takes what the engine takes. The engine
  // refuses a length outside HOST_EXTENSION_HOURS, so a wider range here would
  // offer a length that fails after the press.
  it("keeps the duration range of the deadline card equal to the engine's", () => {
    const engine = readFileSync(
      join(ui, "..", "crates", "swap-engine", "src", "engine", "deadlines.rs"),
      "utf8",
    );
    const range = /HOST_EXTENSION_HOURS: std::ops::RangeInclusive<i64> = (\d+)\.\.=(\d+);/.exec(
      engine,
    );
    expect(range, "HOST_EXTENSION_HOURS is not in engine/deadlines.rs").not.toBeNull();
    const spec = actions.find((action) => action.id === "extend-turn-deadline");
    expect(spec?.durationRange).toEqual([Number(range![1]), Number(range![2])]);
    for (const hours of spec?.alternatives ?? []) {
      expect(hours).toBeGreaterThanOrEqual(Number(range![1]));
      expect(hours).toBeLessThanOrEqual(Number(range![2]));
    }
  });

  it("pins the primaries that wait for their flow", () => {
    for (const pending of pendingPrimaries) {
      const count = scanPrimaries(read(pending.file)).length;
      expect(count, `${pending.file} has ${count} primaries, pinned ${pending.count}`).toBe(
        pending.count,
      );
    }
  });
});
