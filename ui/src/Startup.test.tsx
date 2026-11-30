import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { openUrl } from "@tauri-apps/plugin-opener";
import App from "./App";

// The first launch: the host commands fail while the backend starts.
const failures = vi.hoisted(() => ({
  left: 0,
  error: "table events already exists" as string,
}));

vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return {
    ...original,
    loadMissionControl: (...args: Parameters<typeof original.loadMissionControl>) => {
      if (failures.left > 0) {
        failures.left -= 1;
        // Tauri rejects a failed command with the plain error string.
        return Promise.reject(failures.error);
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

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn().mockResolvedValue(undefined),
}));

const writeText = vi.fn().mockResolvedValue(undefined);

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  window.history.pushState({}, "", "/?demo=1");
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });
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
  vi.mocked(openUrl).mockClear();
  writeText.mockClear();
  failures.left = 0;
  failures.error = "table events already exists";
});

async function advance(milliseconds: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(milliseconds);
  });
}

const dataFolderCases: Array<[string, string, string]> = [
  [
    "MSW-DATA-001",
    "The disk is full. The app cannot save its data in /home/ada/.local/share/org.monsquaz.swap. Free some disk space, then select Retry.",
    "Free some disk space",
  ],
  [
    "MSW-DATA-002",
    "The app cannot write to its data folder /home/ada/.local/share/org.monsquaz.swap. Check the folder permissions, then select Retry.",
    "Check the folder permissions",
  ],
];


/** The toast live regions are always present and empty; count the filled alerts. */
function filledAlerts(): HTMLElement[] {
  return screen
    .queryAllByRole("alert")
    .filter((node) => (node.textContent ?? "").trim().length > 0);
}

describe("start-up", () => {
  // scenario: The app waits on the first start until the event data is ready
  it("keeps the loading state while the backend starts", async () => {
    failures.left = 2;
    render(<App />);
    await advance(300);
    expect(filledAlerts()).toHaveLength(0);
    expect(screen.getByText("Loading")).toBeInTheDocument();
    await advance(5000);
    expect(filledAlerts()).toHaveLength(0);
    expect(
      await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" }),
    ).toBeInTheDocument();
  });

  // scenario: The app waits on the first start until the event data is ready
  it("tries again for at most 8 seconds", async () => {
    failures.left = 100;
    render(<App />);
    await advance(7000);
    expect(filledAlerts()).toHaveLength(0);
    expect(screen.getByText("Loading")).toBeInTheDocument();
    await advance(1000);
    expect(filledAlerts()[0]).toHaveTextContent("Mission control could not load");
  });

  // scenario: The app tells the host what to do when it cannot start
  it("shows plain words, the next step, Retry, the code, and the report", async () => {
    failures.left = 100;
    render(<App />);
    await advance(10000);
    await waitFor(() => expect(filledAlerts()).toHaveLength(1));
    const alert = filledAlerts()[0]!;
    expect(alert).toHaveTextContent("Mission control could not load");
    expect(alert).toHaveTextContent("restart the app");
    expect(alert).toHaveTextContent("MSW-UI-002");
    expect(alert).toHaveTextContent("public GitHub issue");
    expect(document.body).not.toHaveTextContent(/local service|connection problem|service down/i);

    fireEvent.click(within(alert).getByRole("button", { name: "Copy code" }));
    await advance(0);
    expect(writeText).toHaveBeenCalledWith("MSW-UI-002");
    expect(within(alert).getByRole("button", { name: "Copied" })).toBeInTheDocument();

    fireEvent.click(within(alert).getByRole("button", { name: "Report the problem" }));
    await advance(0);
    expect(vi.mocked(openUrl)).toHaveBeenCalledTimes(1);

    failures.left = 0;
    fireEvent.click(within(alert).getByRole("button", { name: "Retry" }));
    expect(filledAlerts()).toHaveLength(0);
    expect(screen.getByText("Loading")).toBeInTheDocument();
    expect(
      await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" }),
    ).toBeInTheDocument();
  });

  // scenario: The app gives a next step when it cannot write its data folder
  it.each(dataFolderCases)("shows the cause for %s at once and keeps the folder out of the report", async (code, message, step) => {
    failures.left = 100;
    failures.error = `${code}: ${message}`;
    render(<App />);
    await advance(300);
    const alert = filledAlerts()[0]!;
    expect(alert).toHaveTextContent("Mission control could not load");
    expect(alert).toHaveTextContent(code);
    expect(alert).toHaveTextContent(step);
    expect(alert).toHaveTextContent("/home/ada/.local/share/org.monsquaz.swap");

    fireEvent.click(within(alert).getByRole("button", { name: "Report the problem" }));
    await advance(0);
    const url = String(vi.mocked(openUrl).mock.calls[0][0]);
    expect(url).toContain(code);
    expect(decodeURIComponent(url)).not.toContain("/home/ada");
  });
});
