import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import App from "./App";
import { createEvent, saveEventSettings, saveSettings } from "./data/client";

// The host commands fail in these tests; the rest of the client stays the
// demo client.
vi.mock("./data/client", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./data/client")>()),
  createEvent: vi.fn(),
  saveEventSettings: vi.fn(),
  saveSettings: vi.fn(),
}));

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

// The text of src-tauri/src/host.rs ACTION_NOT_RECORDED.
const NOT_RECORDED = "Nothing changed. The app could not record the action. Try again.";

beforeEach(() => {
  window.sessionStorage.clear();
  window.history.pushState({}, "", "/?demo=1");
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

describe("host action failures", () => {
  // scenario: A failed audit entry leaves no partial change
  it("tells the host that a failed action did not happen and can run again", async () => {
    vi.mocked(createEvent).mockReset().mockRejectedValue(NOT_RECORDED);
    window.history.pushState({}, "", "/?demo=1&view=setup&state=empty&readiness=ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.change(screen.getByLabelText("Event name"), {
      target: { value: "Winter Swap" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Create event" }));
    expect(
      await screen.findByText(`Could not create the event. ${NOT_RECORDED}`),
    ).toBeInTheDocument();
    // The host stays on the review step and can run the action again.
    const retry = screen.getByRole("button", { name: "Create event" });
    expect(retry).toBeEnabled();
    fireEvent.click(retry);
    expect(createEvent).toHaveBeenCalledTimes(2);
  });

  it("keeps the values and shows why a setup save failed", async () => {
    vi.mocked(saveEventSettings).mockReset().mockRejectedValue(NOT_RECORDED);
    window.history.pushState({}, "", "/?demo=1&view=setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.change(screen.getByLabelText("Round window"), {
      target: { value: "36" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    expect(await screen.findByText(NOT_RECORDED)).toBeInTheDocument();
    expect(screen.getByLabelText("Round window")).toHaveValue(36);
    expect(saveEventSettings).toHaveBeenCalledTimes(1);
  });

  // scenario: A failed settings save keeps the old settings
  it("tells the host that the new settings were not saved", async () => {
    vi.mocked(saveSettings).mockReset().mockRejectedValue("the settings file was not replaced");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    // D-117: no file retention field. Any settings change makes the form dirty.
    const zone = screen.getByLabelText("Event timezone") as HTMLSelectElement;
    const other = Array.from(zone.options).find((option) => option.value !== zone.value)!;
    fireEvent.change(zone, { target: { value: other.value } });
    fireEvent.click(screen.getAllByRole("button", { name: "Save changes" })[0]);
    expect(
      await screen.findByText("Could not save settings. Your changes are still here. Retry."),
    ).toBeInTheDocument();
    expect(screen.queryByText("Settings saved on this computer.")).toBeNull();
  });
});
