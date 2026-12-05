// MSW-271: a second computer cannot change the event, and every view says so.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import App from "./App";
import { loadAuditLog, loadBackupStatus } from "./data/client";
import type { AuditEntry, BackupStatus } from "./types";

vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return {
    ...original,
    loadAuditLog: vi.fn(original.loadAuditLog),
    loadBackupStatus: vi.fn(original.loadBackupStatus),
  };
});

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

  it("clears the read-only gate when the other writer is gone", async () => {
    const actual = vi.mocked(loadBackupStatus).getMockImplementation()!;
    const status = (state: "foreign" | "free"): BackupStatus => ({
      folderName: null,
      folderError: null,
      lastFailure: null,
      checkedAt: 1_800_000_000,
      keepTransition: 20,
      keepDaily: 14,
      backups: [],
      writer:
        state === "foreign"
          ? {
              state,
              heartbeatAt: 1_800_000_000,
              lostLockAt: null,
              ownerName: "3f9c1a2e",
              newerCopy: null,
            }
          : { state, heartbeatAt: null, lostLockAt: null },
      restoreCheck: null,
    });
    vi.mocked(loadBackupStatus)
      .mockResolvedValueOnce(status("foreign"))
      .mockResolvedValue(status("free"));
    const polls: Array<() => void> = [];
    const spy = vi.spyOn(window, "setInterval").mockImplementation(((
      handler: TimerHandler,
      timeout?: number,
    ) => {
      if (timeout === 30_000) {
        polls.push(handler as () => void);
      }
      return 0;
    }) as typeof window.setInterval);
    try {
      setUrl("?demo=1&backup=foreign&view=people");
      render(<App />);
      await screen.findByTestId("read-only-banner");
      expect(polls.length).toBeGreaterThan(0);
      await act(async () => {
        for (const poll of polls) {
          poll();
        }
        await Promise.resolve();
      });
      await waitFor(() => expect(screen.queryByTestId("read-only-banner")).not.toBeInTheDocument());
      expect(await screen.findByRole("button", { name: "Add a person" })).toBeEnabled();
    } finally {
      spy.mockRestore();
      vi.mocked(loadBackupStatus).mockReset();
      vi.mocked(loadBackupStatus).mockImplementation(actual);
    }
  });

  it("keeps the event facts in the accessibility tree while read-only", async () => {
    setUrl("?demo=1&state=default&backup=foreign&view=people");
    render(<App />);
    await screen.findByTestId("read-only-banner");
    // Nothing is inert: a screen reader still meets the page.
    expect(document.querySelector("#main [inert]")).toBeNull();
    // The gate disables controls one by one, so reads stay usable.
    expect(document.querySelector("#main fieldset")).not.toBeNull();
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
    // A control that changes the event is off, with the reason on it. The
    // export beside it only reads, so it still works.
    const addPerson = screen.getByRole("button", { name: "Add a person" });
    expect(addPerson).toBeDisabled();
    expect(addPerson).toHaveAccessibleDescription(/read-only because another computer owns it/);
    expect(screen.getByRole("button", { name: "Export CSV" })).toBeEnabled();
    // A control that a view renders as plain HTML names the reason too.
    const rowAction = screen.getByRole("button", { name: "Actions for Noor" });
    expect(rowAction).toBeDisabled();
    await waitFor(() =>
      expect(rowAction).toHaveAccessibleDescription(/read-only because another computer owns it/),
    );
  });

  it("names the read-only reason on a disabled control", async () => {
    setUrl("?demo=1&state=queue&backup=foreign");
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

function auditEntry(id: string, atSeconds: number, action: string): AuditEntry {
  return {
    id,
    at: "Tue 1 Dec",
    atSeconds,
    actor: "Host",
    action,
    subject: "",
    reason: "",
    changes: [],
    details: [],
    code: "MSW-AUDIT",
  };
}

describe("a read-only host still reads and exports", () => {
  it("pages the audit log and exports the CSV while another computer owns the event", async () => {
    const newer = auditEntry("2", 200, "Round opened");
    const older = auditEntry("1", 100, "Event created");
    const pages = [
      { entries: [newer], hasMore: true, total: 2, nextBeforeId: 2 },
      { entries: [older], hasMore: false, total: 2, nextBeforeId: null },
    ];
    vi.mocked(loadAuditLog).mockImplementation(async () => pages.shift() ?? pages[0]);
    const click = vi
      .spyOn(HTMLAnchorElement.prototype, "click")
      .mockImplementation(() => undefined);
    const create = vi.fn(() => "blob:audit");
    const revoke = vi.fn();
    Object.assign(URL, { createObjectURL: create, revokeObjectURL: revoke });
    setUrl("?demo=1&backup=foreign&view=audit");
    render(<App />);
    await screen.findByTestId("read-only-banner");

    // The export is a read: it is on while the event is read-only.
    const exportButton = await screen.findByRole("button", {
      name: "Export CSV",
    });
    expect(exportButton).toBeEnabled();
    fireEvent.click(exportButton);
    await waitFor(() => expect(click).toHaveBeenCalled());
    expect(create).toHaveBeenCalled();

    // Older pages load on request, and the list grows.
    const loadOlder = await screen.findByRole("button", {
      name: "Load older",
    });
    expect(loadOlder).toBeEnabled();
    fireEvent.click(loadOlder);
    expect((await screen.findAllByText("Event created")).length).toBeGreaterThan(0);
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: "Load older" })).not.toBeInTheDocument(),
    );
    click.mockRestore();
  });
});
