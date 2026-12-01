// A success toast leaves on its own within a few seconds; an error stays
// until the host dismisses it. scripts/app-smoke.mjs checks the same rule on
// the built app.
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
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
});

async function advance(milliseconds: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(milliseconds);
  });
}

const toast = () => document.querySelector(".toast");

// Renders the whole app and drives three screens, so it needs more than the
// default 10 s when the suite runs in parallel; the assertions are unchanged.
it("dismisses a success toast after five seconds", { timeout: 20_000 }, async () => {
  render(<App />);
  await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
  fireEvent.click(screen.getByRole("button", { name: /Participants/ }));
  await screen.findByRole("heading", { level: 1, name: /Participants/ });
  fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Pause offers" }));
  expect(
    await screen.findByText(/this changes nothing here/i),
  ).toBeInTheDocument();

  await advance(4000);
  expect(toast()).not.toBeNull();
  await advance(2000);
  expect(toast()).toBeNull();
});
