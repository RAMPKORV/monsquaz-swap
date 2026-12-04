// R9 host review follow-ups (D-127). Each test names the route that the host
// could not finish and the state that now lets them finish it.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import App from "./App";
import { resetDemoBlocks } from "./data/demo";
import { resetDemoEvent } from "./data/demoStore";

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn().mockResolvedValue(null),
  save: vi.fn().mockResolvedValue(null),
}));

vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: vi.fn().mockResolvedValue(true),
  requestPermission: vi.fn().mockResolvedValue("granted"),
  sendNotification: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn().mockResolvedValue(undefined),
}));

function setUrl(search: string) {
  window.history.pushState({}, "", `/${search}`);
}

beforeEach(() => {
  window.sessionStorage.clear();
  resetDemoEvent();
  resetDemoBlocks();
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

describe("an unblock returns a removed person to the Restore route", () => {
  // scenario: The host unblocks a removed person and restores them
  it("refreshes the participant row before the host opens Participants", async () => {
    setUrl("?demo=1&state=queue&view=settings&blocks=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(await screen.findByRole("button", { name: "Unblock Noor (Autumn Queue)" }));
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: /Unblock Noor/ })).not.toBeInTheDocument(),
    );

    const nav = screen.getByRole("navigation", { name: "Event" });
    fireEvent.click(within(nav).getByRole("button", { name: "Participants" }));
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    const restore = await screen.findByRole("button", { name: "Restore" });
    expect(restore).toBeEnabled();
    fireEvent.click(restore);
    const dialog = screen.getByRole("dialog", { name: "Restore Noor?" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Restore person" }));
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "Restore Noor?" })).not.toBeInTheDocument(),
    );
  });
});
