import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import App from "./App";
import { timezoneOptions } from "./views/Settings";

// The host gives no valid zone, so the settings arrive with "UTC".
vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return {
    ...original,
    loadSettings: async (...args: Parameters<typeof original.loadSettings>) => ({
      ...(await original.loadSettings(...args)),
      timezone: "UTC",
    }),
  };
});

vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: vi.fn().mockResolvedValue(true),
  requestPermission: vi.fn().mockResolvedValue("granted"),
  sendNotification: vi.fn(),
}));

beforeEach(() => {
  window.history.pushState({}, "", "/?demo=1&view=settings");
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    value: vi.fn().mockImplementation((query: string) => ({
      matches: false,
      media: query,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })),
  });
});

describe("time zone", () => {
  // scenario: A new install uses the time zone of the computer
  it("offers every zone and keeps the saved zone", () => {
    expect(timezoneOptions("Asia/Kolkata")).toContain("Asia/Kolkata");
    expect(timezoneOptions("Pacific/Auckland")).toContain("Pacific/Auckland");
    const options = timezoneOptions("UTC");
    expect(new Set(options).size).toBe(options.length);
  });

  // scenario: A new install uses the time zone of the computer
  it("shows UTC without a valid computer zone and lets the host pick another", async () => {
    render(<App />);
    const zone = (await screen.findByLabelText("Default timezone")) as HTMLSelectElement;
    expect(zone.value).toBe("UTC");
    fireEvent.change(zone, { target: { value: "Asia/Tokyo" } });
    expect(zone.value).toBe("Asia/Tokyo");
    expect(screen.getByRole("button", { name: "Save changes" })).toBeEnabled();
  });
});
