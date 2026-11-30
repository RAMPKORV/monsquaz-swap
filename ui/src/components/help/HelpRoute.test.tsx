import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import App from "../../App";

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

/** The app remembers the URL in module state, so each test sets its own. */
function setUrl(search: string) {
  window.history.pushState({}, "", `/${search}`);
}

describe("help entry points", () => {
  it("opens all five pages from the single Help control", async () => {
    setUrl("?demo=1&view=mission");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });

    fireEvent.click(screen.getByRole("button", { name: "Open help" }));
    const titles = [
      "What this app does",
      "Joining and seeds",
      "Rounds and deadlines",
      "The reveal",
      "If something goes wrong",
    ];
    for (const title of titles) {
      expect(screen.getByRole("button", { name: title })).toBeVisible();
    }
    fireEvent.click(screen.getByRole("button", { name: "The reveal" }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "The reveal" }),
    ).toBeVisible();
  });

  it("opens help from the command palette", async () => {
    setUrl("?demo=1&view=mission");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });

    fireEvent.click(screen.getByRole("button", { name: /Jump to/ }));
    fireEvent.click(screen.getByRole("option", { name: /Open help/ }));
    expect(
      await screen.findByRole("heading", {
        level: 1,
        name: "What this app does",
      }),
    ).toBeVisible();
  });
});
