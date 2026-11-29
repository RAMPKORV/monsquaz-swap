// Mode-aware host copy: an async event speaks queue, wave, and release. A
// classic event keeps round numbers. The scanner lists every string it reads
// so a view that renders nothing cannot make the test pass.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import App from "./App";
import { resetDemoPlan, resetDemoReveal } from "./data/client";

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

const BANNED = /\bround\b/i;

function setUrl(search: string) {
  window.history.pushState({}, "", `/${search}`);
}

/** Every host-facing string the page shows: text, labels, titles, and help. */
export function pageStrings(): string[] {
  const text = (node: Node | null): string => node?.textContent?.trim() ?? "";
  const values: string[] = [];
  const seen = new Set<string>();
  const add = (value: string) => {
    if (value.length > 0 && !seen.has(value)) {
      seen.add(value);
      values.push(value);
    }
  };
  for (const element of Array.from(document.body.querySelectorAll("*"))) {
    for (const attribute of [
      "aria-label",
      "aria-description",
      "title",
      "placeholder",
      "alt",
    ]) {
      add(element.getAttribute(attribute) ?? "");
    }
    for (const child of Array.from(element.childNodes)) {
      if (child.nodeType === Node.TEXT_NODE) {
        add(text(child));
      }
    }
  }
  add(document.body.textContent ?? "");
  return values;
}

function expectNoRound(view: string, anchor: string) {
  const strings = pageStrings();
  expect(
    strings.some((value) => value.includes(anchor)),
    `${view}: the scan did not read "${anchor}". Scanned ${strings.length} strings, first: ${strings.slice(0, 40).join(" | ")}`,
  ).toBe(true);
  expect(strings.length, `${view}: the scan is empty`).toBeGreaterThan(8);
  const found = strings.filter((value) => BANNED.test(value));
  expect(found, `${view}: async copy says round`).toEqual([]);
}

beforeEach(() => {
  window.sessionStorage.clear();
  resetDemoReveal();
  resetDemoPlan();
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

describe("async copy", () => {
  it("keeps the whole async mission in queue language", async () => {
    setUrl("?demo=1&state=async&view=mission");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Async Autumn Queue" });
    const primary = screen.getByRole("button", { name: "Send offers now" });
    expect(primary).toHaveClass("button--primary");
    expect(screen.queryByText(/Nothing needs you/)).not.toBeInTheDocument();
    expectNoRound("mission", "Send offers now");
  });

  it("keeps the async people view in queue language", async () => {
    setUrl("?demo=1&state=async&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    expectNoRound("people", "Participants");
  });

  it("keeps the async plan view in queue language", async () => {
    setUrl("?demo=1&state=async&view=plan");
    render(<App />);
    await screen.findByRole("heading", { name: "No schedule to plan" });
    expectNoRound("plan", "No schedule to plan");
  });

  it("keeps the async reveal in wave language", async () => {
    setUrl("?demo=1&state=async&view=reveal");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    await screen.findByRole("heading", { name: "Credits" });
    expectNoRound("reveal", "Credits");
  });

  it("keeps the release notification in wave language", async () => {
    setUrl("?demo=1&state=async&view=settings");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expectNoRound("settings", "Wave releases");
  });

  it("keeps round words correct for a classic event", async () => {
    setUrl("?demo=1&view=mission");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const strings = pageStrings();
    expect(strings.some((value) => /\bR0\d\b/.test(value))).toBe(true);
    expect(strings.some((value) => BANNED.test(value))).toBe(true);
  });
});
