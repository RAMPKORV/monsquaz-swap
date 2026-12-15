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
        "Seed owner names are hidden in track lines. Participant names stay visible on this page, so do not share it.",
      ),
    ).toBeInTheDocument();
    // People has no second switch of its own.
    expect(screen.queryByRole("button", { name: /Hide names \(for screen sharing\)/ })).toBeNull();
  });

  // scenario: Leaving the reveal restores the pre-reveal Hide names value
  it("restores the pre-reveal Hide names value when the host leaves Reveal", async () => {
    window.history.pushState({}, "", "/?demo=1&state=default");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const rail = screen.getByRole("navigation", { name: "Event" });
    const topbar = document.querySelector<HTMLElement>(".topbar")!;
    expect(within(topbar).getByRole("button", { name: "Hide names" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
    fireEvent.click(within(rail).getByRole("button", { name: "Reveal" }));
    expect(await screen.findByText("Names hidden")).toBeInTheDocument();
    fireEvent.click(within(rail).getByRole("button", { name: "Participants" }));
    expect(await within(topbar).findByRole("button", { name: "Hide names" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
  });
});

describe("Hide names masks bare names on mission control (R5 M2, D-124)", () => {
  // scenario: Hide names masks every person the mission names
  it("masks seed owners and editors in the facts, the pack review, and the decisions", async () => {
    window.history.pushState({}, "", "/?demo=1&state=default&packReview=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const topbar = document.querySelector<HTMLElement>(".topbar")!;
    fireEvent.click(within(topbar).getByRole("button", { name: "Hide names" }));
    const main = document.querySelector<HTMLElement>("main")!;
    const names = ["Kwame", "Hana", "Priya", "Zeynep", "Tove", "Jonas"];
    const checkNoNames = () => {
      const text = main.textContent ?? "";
      for (const name of names) {
        expect(text, name).not.toMatch(new RegExp(`\\b${name}\\b`));
      }
      return text;
    };
    // The open deadline card keeps its consequence line masked too.
    expect(checkNoNames()).toContain("A person never gets this track again.");
    // Open the pack review row, so its per-person rows render.
    const packRow = screen.getByText("Pack review").closest("li") as HTMLElement;
    fireEvent.click(within(packRow).getByRole("button", { name: /^(Open|Needs your decision):/ }));
    expect(
      await screen.findByText(/differs from the starter pack|differ from the starter pack/),
    ).toBeInTheDocument();
    const text = checkNoNames();
    expect(text).toContain("A track (a person, late)");
    // The review rows keep the two choices, and the person reads "a person".
    expect(screen.getAllByRole("button", { name: "Keep" }).length).toBeGreaterThan(0);
    expect(main.textContent).toContain("a person");
  });

  // scenario: Hide names masks every person the mission names
  it("masks the late seed name and its title", async () => {
    window.history.pushState({}, "", "/?demo=1&state=join-late");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const topbar = document.querySelector<HTMLElement>(".topbar")!;
    expect(await screen.findByText("Hana sent a late seed")).toBeInTheDocument();
    fireEvent.click(within(topbar).getByRole("button", { name: "Hide names" }));
    expect(await screen.findByText("A person sent a late seed")).toBeInTheDocument();
    const main = document.querySelector<HTMLElement>("main")!;
    expect(main.textContent ?? "").not.toMatch(/\bHana\b/);
    expect(main.textContent ?? "").not.toMatch(/late seed from Hana/);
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
