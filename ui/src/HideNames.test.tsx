// R2 S2 / D-113: one screen-sharing switch for the whole app. The top bar
// carries it, and every view reads the same state.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import App from "./App";
import { resetDemoPlan, resetDemoReveal } from "./data/client";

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
