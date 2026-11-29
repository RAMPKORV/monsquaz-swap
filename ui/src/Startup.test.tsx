import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, within } from "@testing-library/react";
import App from "./App";

// The first launch: the host commands fail while the backend starts.
const failures = vi.hoisted(() => ({ left: 0 }));

vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return {
    ...original,
    loadMissionControl: (...args: Parameters<typeof original.loadMissionControl>) => {
      if (failures.left > 0) {
        failures.left -= 1;
        // Tauri rejects a failed command with the plain error string.
        return Promise.reject("table events already exists");
      }
      return original.loadMissionControl(...args);
    },
  };
});

vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: vi.fn().mockResolvedValue(true),
  requestPermission: vi.fn().mockResolvedValue("granted"),
  sendNotification: vi.fn(),
}));

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  window.history.pushState({}, "", "/?demo=1");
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

afterEach(() => {
  vi.useRealTimers();
  failures.left = 0;
});

async function advance(milliseconds: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(milliseconds);
  });
}

describe("start-up", () => {
  // TODO(first-launch) map after Gherkin approval: The app waits for the backend on the first start
  it("keeps the loading state while the backend starts", async () => {
    failures.left = 2;
    render(<App />);
    await advance(300);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByText("Loading")).toBeInTheDocument();
    await advance(5000);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(
      await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" }),
    ).toBeInTheDocument();
  });

  // TODO(first-launch) map after Gherkin approval: The app tells the host what to do when it cannot start
  it("shows plain words and the next step when the backend stays down", async () => {
    failures.left = 100;
    render(<App />);
    await advance(10000);
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Couldn't start");
    expect(alert).toHaveTextContent("restart the app");
    expect(alert).toHaveTextContent("MSW-UI-002");
    expect(
      within(alert).getByRole("button", { name: "Report the problem" }),
    ).toBeInTheDocument();
    expect(alert).not.toHaveTextContent("report the problem.");
    expect(document.body).not.toHaveTextContent(/local service|connection problem|service down/i);
  });
});
