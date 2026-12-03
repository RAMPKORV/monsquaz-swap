// R2 S2 / D-113: one screen-sharing switch for the whole app. The top bar
// carries it, and every view reads the same state.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import App from "./App";
import { resetDemoPlan, resetDemoReveal } from "./data/client";
import fixture from "./data/fixtures/schedule-review.json";

vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: vi.fn().mockResolvedValue(true),
  requestPermission: vi.fn().mockResolvedValue("granted"),
  sendNotification: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn().mockResolvedValue(undefined),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn().mockResolvedValue(null),
  save: vi.fn().mockResolvedValue(null),
}));

beforeEach(() => {
  window.sessionStorage.clear();
  resetDemoReveal();
  resetDemoPlan();
  window.history.pushState({}, "", "/?demo=1&state=default");
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    value: vi.fn().mockImplementation((query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    })),
  });
});

describe("one Hide names switch (R2 S2)", () => {
  // scenario: One Hide names switch serves every view
  it("hides names in every view from the top bar", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const topbar = document.querySelector<HTMLElement>(".topbar")!;
    const toggle = within(topbar).getByRole("button", { name: "Hide names" });
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-pressed", "true");

    const rail = screen.getByRole("navigation", { name: "Event" });
    fireEvent.click(within(rail).getByRole("button", { name: "Participants" }));
    expect(
      await screen.findByText(
        "Seed owner names are hidden for screen sharing. The app says “a track”.",
      ),
    ).toBeInTheDocument();
    // People has no second switch of its own.
    expect(screen.queryByRole("button", { name: /Hide names \(for screen sharing\)/ })).toBeNull();
  });

  it("keeps the names hidden after the reveal view hid them", async () => {
    window.history.pushState({}, "", "/?demo=1&state=default&view=reveal");
    render(<App />);
    expect(await screen.findByText("Names hidden")).toBeInTheDocument();
    const rail = screen.getByRole("navigation", { name: "Event" });
    fireEvent.click(within(rail).getByRole("button", { name: "Participants" }));
    const topbar = document.querySelector<HTMLElement>(".topbar")!;
    expect(await within(topbar).findByRole("button", { name: "Hide names" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  });
});

describe("Hide names masks who edits what (R4 M3, D-123)", () => {
  // scenario: Hide names masks the schedule matrix
  it("shows no participant name in the schedule matrix or graph", async () => {
    const plan = fixture.views.plan as {
      matrix: { cells: { participantName: string }[] }[];
      seedOwners: { ownerName: string }[];
    };
    const names = new Set(
      plan.matrix.flatMap((row) => row.cells.map((cell) => cell.participantName)).filter(Boolean),
    );
    expect(names.size).toBeGreaterThan(1);
    window.history.pushState({}, "", "/?demo=1&state=schedule-review&view=plan");
    render(<App />);
    const matrix = await screen.findByRole("table", { name: /assignment matrix/ });
    // Off by default: the host sees every name.
    expect(
      within(matrix)
        .getAllByText(/\S/)
        .some((node) => names.has(node.textContent ?? "")),
    ).toBe(true);
    const topbar = document.querySelector<HTMLElement>(".topbar")!;
    fireEvent.click(within(topbar).getByRole("button", { name: "Hide names" }));
    const main = document.querySelector<HTMLElement>("main")!;
    const text = main.textContent ?? "";
    const labels = Array.from(main.querySelectorAll("[aria-label],[title]"))
      .map((node) => `${node.getAttribute("aria-label") ?? ""} ${node.getAttribute("title") ?? ""}`)
      .join(" ");
    for (const name of names) {
      expect(text, name).not.toMatch(new RegExp(`\\b${name}\\b`));
      expect(labels, name).not.toMatch(new RegExp(`\\b${name}\\b`));
    }
    expect(within(matrix).getAllByText("Person").length).toBeGreaterThan(0);
  });
});
