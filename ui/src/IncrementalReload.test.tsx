import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import App from "./App";
import {
  decideExtension,
  loadAuditLog,
  loadMissionControl,
  loadPeople,
  loadPlan,
  loadRevealPackage,
  loadSettings,
  loadSetup,
} from "./data/client";
import type { AuditEntry } from "./types";
import {
  demoAuditLog,
  demoMissionControl,
  demoPeople,
  demoPlan,
  demoRevealPackage,
  demoSettings,
  demoSetup,
} from "./data/demo";

// The host runs for real here: every load is a mock that returns fixture data,
// and demo mode is off, so an action goes through the same refresh path a
// packaged app uses (MSW-261).
vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return {
    ...original,
    isDemoMode: () => false,
    loadMissionControl: vi.fn(),
    loadSettings: vi.fn(),
    loadAuditLog: vi.fn(),
    loadSetup: vi.fn(),
    loadPeople: vi.fn(),
    loadPlan: vi.fn(),
    loadRevealPackage: vi.fn(),
    decideExtension: vi.fn(),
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

beforeEach(() => {
  window.sessionStorage.clear();
  setUrl("?view=mission");
  vi.mocked(loadMissionControl).mockImplementation(() => demoMissionControl("default"));
  vi.mocked(loadSettings).mockImplementation(() => demoSettings("default"));
  vi.mocked(loadSetup).mockImplementation(() => demoSetup("default"));
  vi.mocked(loadPeople).mockImplementation(() => demoPeople("default"));
  vi.mocked(loadPlan).mockImplementation(() => demoPlan("default"));
  vi.mocked(loadRevealPackage).mockImplementation(
    () => demoRevealPackage("default") as ReturnType<typeof loadRevealPackage>,
  );
  vi.mocked(loadAuditLog).mockImplementation(async () => {
    const entries = await demoAuditLog("default");
    return {
      entries,
      hasMore: false,
      total: entries.length,
      nextBeforeId: null,
    };
  });
  vi.mocked(decideExtension).mockReset();
  vi.mocked(loadMissionControl).mockClear();
  vi.mocked(loadPeople).mockClear();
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

afterEach(() => {
  vi.useRealTimers();
});

describe("incremental reload", () => {
  it("keeps the mission card on screen while a decision is saved", async () => {
    render(<App />);
    await waitFor(() => expect(document.querySelector(".view.mission")).not.toBeNull());
    // The bot card is the first row here; open the waiting decision.
    fireEvent.click(
      await screen.findByRole("button", {
        name: /^(Open|Needs your decision): Priya asked for 6 more hours/,
      }),
    );
    const card = await screen.findByRole("heading", {
      level: 2,
      name: /Priya asked for 6 more hours/,
    });

    // Hold the decision open so the test sees the exact render between the
    // command and the refresh.
    let settle: (status: "approved") => void = () => undefined;
    vi.mocked(decideExtension).mockReturnValue(
      new Promise((resolve) => {
        settle = resolve;
      }),
    );
    const peopleBefore = vi.mocked(loadPeople).mock.calls.length;
    fireEvent.click(screen.getByRole("button", { name: /Approve 6 hours/ }));
    // While the command runs the card stays on screen and no skeleton
    // replaces the page. It closes only after the answer arrives.
    await act(async () => {
      await Promise.resolve();
    });
    expect(document.body.contains(card)).toBe(true);
    expect(document.querySelector(".skeleton")).toBeNull();
    await act(async () => {
      settle("approved");
      await Promise.resolve();
    });
    // Only the mission command loaded again.
    expect(vi.mocked(loadMissionControl).mock.calls.length).toBeGreaterThan(1);
    expect(vi.mocked(loadPeople).mock.calls.length).toBe(peopleBefore);
  });

  it("keeps the round list on screen when the poll runs", async () => {
    // The interval must be created under the fake clock to advance it.
    vi.useFakeTimers();
    await act(async () => {
      render(<App />);
      for (let i = 0; i < 30; i += 1) {
        await Promise.resolve();
      }
    });
    const rounds = document.querySelector(".rounds__list");
    expect(rounds).not.toBeNull();
    const loadsBefore = vi.mocked(loadMissionControl).mock.calls.length;
    const peopleBefore = vi.mocked(loadPeople).mock.calls.length;

    await act(async () => {
      vi.advanceTimersByTime(30_000);
      for (let i = 0; i < 30; i += 1) {
        await Promise.resolve();
      }
    });

    // The poll refreshed one command and left the table where it was.
    expect(vi.mocked(loadMissionControl).mock.calls.length).toBeGreaterThan(loadsBefore);
    expect(vi.mocked(loadPeople).mock.calls.length).toBe(peopleBefore);
    expect(document.body.contains(rounds)).toBe(true);
    expect(document.querySelector(".skeleton")).toBeNull();
  });
  it("loads older audit entries only when the host asks", async () => {
    const entry = (id: number, action: string): AuditEntry => ({
      id: `audit-${id}`,
      at: "27 Nov, 20:00",
      atSeconds: id,
      actor: "Host",
      action,
      subject: "",
      reason: "",
      changes: [],
      details: [],
      code: `A-${String(id).padStart(4, "0")}`,
    });
    setUrl("?view=audit");
    vi.mocked(loadAuditLog)
      .mockResolvedValueOnce({
        entries: [entry(2, "Newest action")],
        hasMore: true,
        total: 2,
        nextBeforeId: 2,
      })
      .mockResolvedValueOnce({
        entries: [entry(1, "Oldest action")],
        hasMore: false,
        total: 2,
        nextBeforeId: null,
      });
    render(<App />);
    await screen.findByRole("button", { name: "Load older" });
    // The first page came from the start-up load, not from a second call.
    expect(vi.mocked(loadAuditLog)).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("Oldest action")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Load older" }));

    expect((await screen.findAllByText("Oldest action")).length).toBeGreaterThan(0);
    expect(vi.mocked(loadAuditLog)).toHaveBeenLastCalledWith("default", 2);
    expect(screen.queryByRole("button", { name: "Load older" })).not.toBeInTheDocument();
  });
});
