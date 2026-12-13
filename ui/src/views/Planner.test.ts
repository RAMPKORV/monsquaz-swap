import { type ComponentProps, createElement } from "react";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { demoPlan } from "../data/demo";
import type { PlanData } from "../types";
import { infeasibleFix, planChip, planLegend, plannerGapCount, PlannerView } from "./Planner";

function view(data: PlanData, over: Partial<ComponentProps<typeof PlannerView>> = {}) {
  const noop = vi.fn();
  return createElement(PlannerView, {
    data,
    onAction: noop,
    onGeneratePlan: noop,
    onEditAssignment: vi.fn(async () => {}),
    onLoadCandidates: vi.fn(async () => []),
    onLoadFillInReview: vi.fn(async () => ({}) as never),
    onAssignFillIn: vi.fn(async () => {}),
    onPassFillIn: vi.fn(async () => {}),
    onRepairGroups: noop,
    onStartEvent: noop,
    onRedactionChange: noop,
    onLoadHandover: vi.fn(async () => ({}) as never),
    onExportHandover: vi.fn(async () => true),
    ...over,
  });
}

describe("plannerGapCount", () => {
  it("counts the larger of the plan tally and the lock check", () => {
    // MSW-285: the banner and the chip print one number.
    expect(
      plannerGapCount({
        committed: false,
        gaps: 3,
        lockCheck: { holes: [1, 2, 3, 4, 5] },
      }),
    ).toBe(5);
    expect(plannerGapCount({ committed: false, gaps: 3, lockCheck: { holes: [1] } })).toBe(3);
    expect(plannerGapCount({ committed: true, gaps: 3, lockCheck: null })).toBe(3);
    expect(plannerGapCount({ committed: false, gaps: 0, lockCheck: null })).toBe(0);
  });
});

describe("planChip", () => {
  // scenario: A committed schedule shows its empty cells
  it("never says Locked without the empty-cell count", () => {
    expect(
      planChip({
        infeasible: false,
        noPlan: false,
        status: "Committed",
        committed: true,
        holeCount: 2,
      }),
    ).toEqual({ label: "Locked · 2 empty spots", tone: "warn" });
  });

  it("stays neutral when a locked plan has no empty cell", () => {
    expect(
      planChip({
        infeasible: false,
        noPlan: false,
        status: "Committed",
        committed: true,
        holeCount: 0,
      }),
    ).toEqual({ label: "Locked", tone: "muted" });
  });
});

describe("planLegend", () => {
  it("says R01 shows the seeder, not an editor", () => {
    const lines = planLegend(true).join(" ");
    expect(lines).toContain("R01 shows who seeded the track");
    expect(lines).not.toContain("Each cell shows who edits");
  });

  it("defines Gap and the shuffle mark", () => {
    const lines = planLegend(true).join(" ");
    expect(lines).toContain("An empty spot means that no person edits");
    expect(lines).toContain("shuffle mark");
  });

  it("drops the fill-in mark when a fill-in cannot start", () => {
    expect(planLegend(false).join(" ")).not.toContain("shuffle mark");
  });
});

describe("the R1 seed band", () => {
  beforeEach(() => {
    window.history.pushState({}, "", "/");
  });

  // scenario: The host planner shows the R1 seed band
  it("shows one R1 seed owner per track and hides the band from participants", async () => {
    const data = await demoPlan("default");
    const host = render(view(data));
    // One R1 seed row per track, and each cell names the seed owner.
    expect(screen.getAllByTitle(/^Seeded by /)).toHaveLength(data.matrix.length);
    // The seed column is R01, and the exchange matrix starts at R02.
    const headers = screen.getAllByRole("columnheader").map((header) => header.textContent ?? "");
    expect(headers.some((header) => header.startsWith("R01"))).toBe(true);
    expect(headers).toContain("R02");
    host.unmount();
    // The same band is host-only: the participant preview hides every owner.
    window.history.pushState({}, "", "/?participant=1");
    render(view(data));
    expect(screen.queryAllByTitle(/^Seeded by /)).toHaveLength(0);
    expect(screen.getAllByText("Seed owner hidden").length).toBeGreaterThan(0);
  });
});

describe("the group people list", () => {
  // MSW-305: each name gets its own line, not one comma string.
  it("renders one list item per person", async () => {
    const data = await demoPlan("flexible");
    const group = data.groups.find((item) => item.participants.length > 1);
    expect(group).toBeDefined();
    window.history.pushState({}, "", "/");
    render(view(data));
    const lists = screen.getAllByLabelText(`People in group ${group!.name}`);
    expect(lists.length).toBeGreaterThan(0);
    for (const list of lists) {
      expect(list.querySelectorAll("li")).toHaveLength(group!.participants.length);
    }
  });
});

describe("the warnings jump", () => {
  // scenario: Show warnings keeps the shell in place
  // MSW-305: the jump scrolls the content, not the fixed shell.
  it("focuses the warnings heading without changing the hash", async () => {
    const data = await demoPlan("flexible");
    window.history.pushState({}, "", "/");
    render(view(data));
    fireEvent.click(screen.getAllByRole("link", { name: "Show warnings" })[0]!);
    expect(window.location.hash).toBe("");
    expect(screen.getByRole("heading", { name: "Planner warnings" })).toHaveFocus();
  });
});

describe("infeasibleFix", () => {
  it("opens the claim cap control named as the cause", () => {
    const fix = infeasibleFix(
      'Kwame edits up to 3 tracks, but full coverage needs 11 turns from everyone. Raise Kwame\'s tracks to edit in Participants, or set Participation to "Gaps allowed" in Event setup.',
    );
    expect(fix.label).toBe("Open participants");
    expect(fix.detail).toMatch(/tracks to edit/i);
  });

  it("opens the participation setting when no cap is named", () => {
    const fix = infeasibleFix("An away range blocks the plan. Switch Participation.");
    expect(fix.label).toBe("Open participation settings");
    // R2 S5: the fix names the option label that the setup shows.
    expect(fix.detail).toBe('Set Participation to "Gaps allowed" in Event setup.');
  });
});

describe("the manual plan edit", () => {
  it("cannot save twice or close while the first save runs", async () => {
    window.history.pushState({}, "", "/");
    const data = await demoPlan("flexible");
    let finish: () => void = () => undefined;
    const onEditAssignment = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    render(
      view(data, {
        onEditAssignment,
        onLoadCandidates: vi.fn(async () => [
          { participantId: "u-mira", participantName: "Mira", currentTrack: "S00001" },
        ]),
      }),
    );
    fireEvent.click(screen.getAllByRole("button", { name: /^Edit R\d/ })[0]!);
    const choose = await screen.findByLabelText("New person");
    fireEvent.change(choose, { target: { value: "u-mira" } });
    const save = screen.getByRole("button", { name: "Save change" });
    fireEvent.click(save);
    fireEvent.click(save);
    expect(onEditAssignment).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "Saving…" })).toBeDisabled();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.getByRole("dialog", { name: /Change who edits/ })).toBeInTheDocument();
    await act(async () => finish());
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: /Change who edits/ })).not.toBeInTheDocument(),
    );
  });
});
