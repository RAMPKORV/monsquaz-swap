// MSW-141 (D-079, D-077): the three scripted flows keep their step bounds.
//
// - A flow never takes more steps than its bound. A new step fails here.
// - The setup flow is bound to the wizard's own step list (`createSteps`), so a
//   third create page fails until the bound is reviewed.
// - The fill-in and reveal flows are bound to the `data-flow-step` markers in
//   their dialogs, so a marker without a declared step fails, and a declared
//   step without a marker fails.
// - The numbers in docs/UX_CONTRACT.md equal the numbers here. A bound cannot
//   loosen in code without the document changing in the same commit.
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { createSteps } from "../views/Setup";
import { flows } from "./flows";
import { scanFlowSteps } from "./scan";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const root = join(ui, "..");
const read = (file: string) => readFileSync(join(ui, "src", file), "utf8");

/** The bounds table in docs/UX_CONTRACT.md: flow id -> maximum steps. */
function documentedBounds(source: string): Record<string, number> {
  const bounds: Record<string, number> = {};
  for (const match of source.matchAll(/^\| `([\w-]+)` \| (\d+) \|/gm)) {
    bounds[match[1]!] = Number(match[2]);
  }
  return bounds;
}

describe("flow step bounds (MSW-141)", () => {
  it("keeps every flow inside its bound", () => {
    for (const flow of flows) {
      expect(flow.steps.length, `${flow.id} takes ${flow.steps.length} steps`).toBeLessThanOrEqual(
        flow.max,
      );
    }
  });

  it("reads the numbers from docs/UX_CONTRACT.md", () => {
    const documented = documentedBounds(readFileSync(join(root, "docs/UX_CONTRACT.md"), "utf8"));
    for (const flow of flows) {
      expect(documented[flow.id], `docs/UX_CONTRACT.md has no bound for ${flow.id}`).toBe(flow.max);
    }
    expect(Object.keys(documented).sort()).toEqual(flows.map((flow) => flow.id).sort());
  });

  it("binds the setup flow to the wizard's own step list", () => {
    const setup = flows.find((flow) => flow.boundTo === "createSteps")!;
    expect(setup.id).toBe("setup-create");
    expect(setup.steps).toEqual(createSteps().map((step) => step.id));
  });

  it("binds the other flows to the markers their dialogs render", () => {
    for (const flow of flows) {
      if (flow.boundTo !== "markers") continue;
      const markers = flow.files.flatMap((file) => scanFlowSteps(read(file)));
      expect(markers.sort(), `${flow.id} markers`).toEqual([...flow.steps].sort());
    }
  });
});
