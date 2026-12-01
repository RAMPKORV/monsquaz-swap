// Step bounds for the three scripted flows (MSW-141, D-079, D-077).
//
// A flow is the work the host does from one result to the next. The bound is a
// task-model number: the fewest steps that keep the functionality. A step is a
// decision the host makes, not a field and not a click.
//
// `flows.test.ts` fails when a flow grows past its bound, when a step marker in
// the view is not declared here, or when the numbers in docs/UX_CONTRACT.md
// differ. `weakens` is false for every flow: no flow may loosen it alone.

export type FlowId = "setup-create" | "fill-in" | "reveal-publish";

export type FlowSpec = {
  id: FlowId;
  /** The step ids, in the order the host meets them. */
  steps: readonly string[];
  /** The most steps the flow may take. The same number is in UX_CONTRACT.md. */
  max: number;
  /**
   * Where the steps come from. `createSteps` reads the wizard's own step list,
   * so a third create page fails here. `markers` reads `data-flow-step`
   * attributes in the rendered dialogs.
   */
  boundTo: "createSteps" | "markers";
  /** The files that render the flow. */
  files: readonly string[];
};

export const flows: readonly FlowSpec[] = [
  {
    id: "setup-create",
    steps: ["start", "review"],
    max: 2,
    boundTo: "createSteps",
    files: ["views/Setup.tsx"],
  },
  {
    id: "fill-in",
    steps: ["review-target", "send-offer"],
    max: 2,
    boundTo: "markers",
    files: ["FillInLauncher.tsx"],
  },
  {
    id: "reveal-publish",
    steps: ["check-publish", "publish"],
    max: 2,
    boundTo: "markers",
    files: ["PublishDialog.tsx"],
  },
];

/** The entry for a flow id. An unknown id fails in the test, not on screen. */
export function flowSpec(id: FlowId): FlowSpec {
  const spec = flows.find((flow) => flow.id === id);
  if (!spec) {
    throw new Error(`The flow "${id}" has no step bound (D-079).`);
  }
  return spec;
}
