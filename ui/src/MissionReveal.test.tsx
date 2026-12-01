// Mission control after the last round when the reveal channel is not mapped.
// The engine fixture maps the channel, so this file replaces only the next
// action with the one that host_mission_control returns without a channel
// (`reveal_next_action` in src-tauri/src/host.rs).
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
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

vi.mock("./data/demo", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./data/demo")>();
  return {
    ...actual,
    demoMissionControl: async (scenario: Parameters<typeof actual.demoMissionControl>[0]) => {
      const mission = await actual.demoMissionControl(scenario);
      if (mission.nextAction) {
        mission.nextAction = {
          ...mission.nextAction,
          title: "Map the reveal channel",
          detail:
            "Every planned round is complete. Map the reveal channel before you reveal the event.",
          actionLabel: "Map the reveal channel",
        };
      }
      return mission;
    },
  };
});

beforeEach(() => {
  window.sessionStorage.clear();
  resetDemoReveal();
  resetDemoPlan();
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

describe("the reveal presenter in stream-safe mode", () => {
  // scenario: Stream-safe mode hides the mapping
  it("hides the seed owner and contributor names until the host confirms", async () => {
    window.history.pushState({}, "", "/?demo=1&view=reveal");
    render(<App />);
    const toggle = await screen.findByRole("button", { name: "Show names" });
    expect(screen.getByText(/seeded by Seed owner/)).toBeInTheDocument();
    expect(screen.queryByText(/Zeynep/)).not.toBeInTheDocument();
    fireEvent.click(toggle);
    expect(
      await screen.findByRole("dialog", { name: "Show names on screen?" }),
    ).toBeInTheDocument();
    expect(screen.getByText(/seeded by Seed owner/)).toBeInTheDocument();
  });
});

describe("mission control before the reveal", () => {
  // scenario: Mission control leads to the channel settings before the reveal
  it("opens the channel settings when the reveal channel is not mapped", async () => {
    window.history.pushState({}, "", "/?demo=1&state=reveal-ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(
      screen.queryByRole("button", { name: "Reveal event" }),
    ).not.toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "Map the reveal channel" }),
    );
    expect(
      await screen.findByRole("dialog", { name: "Connect the Discord bot" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Channels" })).toBeInTheDocument();
  });
});
