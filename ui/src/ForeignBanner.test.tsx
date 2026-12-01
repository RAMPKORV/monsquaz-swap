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
    const views = ["mission", "setup", "people", "plan", "reveal", "settings", "audit"];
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

  it("keeps the event facts in the accessibility tree while read-only", async () => {
    setUrl("?demo=1&state=default&backup=foreign&view=people");
    render(<App />);
    await screen.findByTestId("read-only-banner");
    // Nothing is inert: a screen reader still meets the page.
    expect(document.querySelector("#main [inert]")).toBeNull();
    expect(document.querySelector("#main fieldset")).toHaveAttribute("disabled");
    expect(
      await screen.findByRole("heading", { level: 1, name: "Participants" }),
    ).toBeInTheDocument();
    // A row of the roster is still a row with its person and its status.
    const rows = screen.getAllByRole("row");
    expect(rows.length).toBeGreaterThan(1);
    expect(rows.some((row) => /Noor/.test(row.textContent ?? ""))).toBe(true);
    expect(
      screen.getByRole("status", { name: /Another computer owns this event/ }),
    ).toBeInTheDocument();
    // A control that a view renders as plain HTML names the reason too.
    const rowAction = screen.getByRole("button", { name: "Actions for Noor" });
    expect(rowAction).toBeDisabled();
    await waitFor(() =>
      expect(rowAction).toHaveAccessibleDescription(/read-only because another computer owns it/),
    );
  });

  it("names the read-only reason on a disabled control", async () => {
    setUrl("?demo=1&state=async&backup=foreign");
    render(<App />);
    await screen.findByTestId("read-only-banner");
    const action = await screen.findByRole("button", {
      name: "Pause the event",
    });
    expect(action).toBeDisabled();
    expect(action).toHaveAccessibleDescription(/read-only because another computer owns it/);
    // The reason is at the control, not only in the banner.
    expect(action.getAttribute("aria-describedby")).toContain("read-only-reason");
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
    await waitFor(() => expect(screen.queryByTestId("read-only-banner")).not.toBeInTheDocument());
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
