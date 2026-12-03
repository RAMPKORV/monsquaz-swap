// Mode-aware host copy: a queue event speaks queue, batch, and release. A
// classic event keeps round numbers. The scanner lists every string it reads
// so a view that renders nothing cannot make the test pass.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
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
    for (const attribute of ["aria-label", "aria-description", "title", "placeholder", "alt"]) {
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
  expect(found, `${view}: queue copy says round`).toEqual([]);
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

describe("queue copy", () => {
  it("keeps the whole queue mission in queue language", async () => {
    setUrl("?demo=1&state=queue&view=mission");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    // The fixture has people who finished a turn, so a batch now makes
    // offers: that is the one call, and it says that the queue also sends
    // each batch by itself (MSW-279).
    // R1 #8: the batch goes by itself, so the card is the quiet line and
    // "Send now" is a secondary button.
    const send = screen.getByRole("button", { name: "Send now" });
    expect(send).toHaveClass("button--secondary");
    expect(screen.getByText(/Send now makes \d+ offers? sooner\./)).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Send now" })).toHaveLength(1);
    expect(
      screen.getByRole("heading", {
        name: /^Nothing needs you\. Batch \d+ goes out by itself on /,
      }),
    ).toBeInTheDocument();
    expectNoRound("mission", "Send now");
  });

  it("keeps the queue people view in queue language", async () => {
    setUrl("?demo=1&state=queue&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    expectNoRound("people", "Participants");
  });

  it("keeps the queue page in queue language and offers its actions", async () => {
    setUrl("?demo=1&state=queue&view=plan");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Queue" });
    expect(screen.getByRole("button", { name: "Send now" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Stop the queue" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open reveal preview" })).toBeInTheDocument();
    expectNoRound("plan", "Send now");
  });

  it("keeps the queue reveal in wave language", async () => {
    setUrl("?demo=1&state=queue&view=reveal");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    await screen.findByRole("heading", { name: "Credits" });
    expectNoRound("reveal", "Credits");
  });

  it("keeps the release notification in wave language", async () => {
    setUrl("?demo=1&state=queue&view=settings");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expectNoRound("settings", "Batch releases");
  });

  it("keeps round words correct for a classic event", async () => {
    setUrl("?demo=1&view=mission");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const strings = pageStrings();
    expect(strings.some((value) => /\bR0\d\b/.test(value))).toBe(true);
    expect(strings.some((value) => BANNED.test(value))).toBe(true);
  });

  it("names the queue step Queue in the nav, the page, and the palette", async () => {
    setUrl("?demo=1&state=queue&view=mission");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    fireEvent.click(screen.getByRole("button", { name: "Queue" }));
    await screen.findByRole("heading", { level: 1, name: "Queue" });
    expect(screen.getByRole("button", { name: "Send now" })).toBeInTheDocument();
    expect(screen.getByText(/Batch \d/)).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(await screen.findByRole("option", { name: /go to queue/i })).toBeInTheDocument();
  });

  it("keeps the Schedule step and planner for a classic event", async () => {
    setUrl("?demo=1&view=mission");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Schedule" }));
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(
      await screen.findByRole("option", { name: /go to schedule planner/i }),
    ).toBeInTheDocument();
    expect(screen.queryByRole("option", { name: /go to queue/i })).not.toBeInTheDocument();
  });
});
