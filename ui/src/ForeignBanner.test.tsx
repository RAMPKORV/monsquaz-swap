// MSW-271: a second computer cannot change the event, and every view says so.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import App from "./App";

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

function setUrl(search: string) {
  window.history.pushState({}, "", `/${search}`);
}

describe("a copy that another computer owns", () => {
  beforeEach(() => {
    setUrl("?demo=1&backup=foreign");
  });

  it("shows one read-only banner on every view and names the owner", async () => {
    const views = [
      "mission",
      "setup",
      "people",
      "plan",
      "reveal",
      "settings",
      "audit",
    ];
    for (const view of views) {
      setUrl(`?demo=1&backup=foreign&view=${view}`);
      const { unmount } = render(<App />);
      const banner = await screen.findByTestId("read-only-banner");
      expect(banner.textContent).toContain("Another computer owns this event");
      expect(banner.textContent).toContain("3f9c1a2e");
      expect(screen.getAllByTestId("read-only-banner")).toHaveLength(1);
      unmount();
    }
  });

  it("turns every control in the view off but keeps the page readable", async () => {
    render(<App />);
    await screen.findByTestId("read-only-banner");
    const main = document.querySelector("#main");
    const gate = main?.querySelector("div[inert]");
    expect(gate).not.toBeNull();
    expect(gate?.textContent).not.toBe("");
    expect(screen.getByTestId("read-only-banner")).not.toHaveAttribute("inert");
  });

  it("takes over after the typed confirmation and switches the banner off", async () => {
    render(<App />);
    await screen.findByTestId("read-only-banner");
    fireEvent.click(
      within(screen.getByTestId("read-only-banner")).getByRole("button", {
        name: "Take over",
      }),
    );
    const dialog = await screen.findByRole("dialog");
    const confirm = within(dialog).getByRole("button", { name: "Take over" });
    expect(confirm).toBeDisabled();
    fireEvent.change(within(dialog).getByLabelText("Confirmation"), {
      target: { value: "TAKE OVER" },
    });
    expect(confirm).not.toBeDisabled();
    fireEvent.click(confirm);
    await waitFor(() =>
      expect(screen.queryByTestId("read-only-banner")).not.toBeInTheDocument(),
    );
  });

  it("offers a reload when the folder holds a newer copy", async () => {
    setUrl("?demo=1&backup=foreign-newer");
    render(<App />);
    const banner = await screen.findByTestId("read-only-banner");
    expect(banner.textContent).toContain("The other computer's copy is newer");
    expect(
      within(banner).getByRole("button", {
        name: "Reload from the other computer's copy",
      }),
    ).toBeInTheDocument();
  });
});
