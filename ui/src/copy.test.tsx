// MSW-207 (c) and (e): every count uses the plural helper, and one screen
// never prints the same sentence twice.
//
// The screen list is the host review matrix: one render per view and state.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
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

const screens = [
  { url: "?demo=1&state=default", name: "mission, active" },
  { url: "?demo=1&state=quiet", name: "mission, quiet" },
  { url: "?demo=1&state=join-late", name: "mission, one late seed" },
  { url: "?demo=1&state=async", name: "mission, async" },
  { url: "?demo=1&state=async-late", name: "mission, async late seed" },
  { url: "?demo=1&state=expiry", name: "mission, expiry" },
  { url: "?demo=1&state=long", name: "mission, long" },
  { url: "?demo=1&state=dense", name: "mission, dense" },
  { url: "?demo=1&state=default&view=settings", name: "settings" },
  { url: "?demo=1&state=empty&view=settings", name: "settings, empty" },
  { url: "?demo=1&state=offline&view=settings&backup=foreign", name: "settings, foreign lock" },
  { url: "?demo=1&state=default&view=reveal", name: "reveal" },
  { url: "?demo=1&state=published&view=reveal", name: "reveal, published" },
  { url: "?demo=1&state=default&view=reveal&dialog=publish", name: "reveal, publish dialog" },
  { url: "?demo=1&state=seed-setup&view=setup", name: "setup" },
  { url: "?demo=1&state=async&view=setup", name: "setup, async" },
  { url: "?demo=1&state=default&view=people", name: "people" },
  { url: "?demo=1&state=default&view=plan", name: "plan" },
  { url: "?demo=1&state=default&view=audit", name: "audit" },
];

/** The count nouns that host copy uses. None takes a plural after 1. */
const countNouns = [
  "seed",
  "track",
  "edit",
  "version",
  "comment",
  "backup",
  "event",
  "release",
  "participant",
  "round",
  "person",
  "pair",
  "claim",
  "file",
  "minute",
  "hour",
  "day",
  "answer",
  "gap",
  "fill-in",
];

function visibleTextNodes(): string[] {
  const main = document.querySelector("#main");
  if (!main) {
    return [];
  }
  const walker = document.createTreeWalker(main, NodeFilter.SHOW_TEXT, {
    acceptNode(node) {
      const parent = node.parentElement;
      if (!parent) {
        return NodeFilter.FILTER_REJECT;
      }
      if (
        // A list row repeats one sentence per person or per entry by design;
        // the duplicate rule is about the page's own copy.
        parent.closest(
          '[aria-hidden="true"], .visually-hidden, script, style, svg, option, select, li, tr, [role="log"]',
        )
      ) {
        return NodeFilter.FILTER_REJECT;
      }
      return NodeFilter.FILTER_ACCEPT;
    },
  });
  const texts: string[] = [];
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const text = node.textContent?.trim() ?? "";
    if (text.length > 0) {
      texts.push(text);
    }
  }
  return texts;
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

describe.each(screens)("$name", ({ url }) => {
  it("prints no broken count and no duplicated sentence", async () => {
    window.history.pushState({}, "", `/${url}`);
    render(<App />);
    await waitFor(
      () =>
        expect(
          document.querySelector('[data-app-status="ready"]'),
        ).not.toBeNull(),
      { timeout: 5000 },
    );
    await screen.findByRole("heading", { level: 1 });
    // The backup card reads its own status after the shell is ready.
    await waitFor(
      () => expect(screen.queryByText("Loading")).not.toBeInTheDocument(),
      { timeout: 3000 },
    );

    const texts = visibleTextNodes();
    for (const text of texts) {
      for (const noun of countNouns) {
        // "1 late seeds" is the bug this gate exists for. A count noun keeps
        // the singular after 1.
        expect(
          text,
          `${text} uses 1 ${noun}s`,
        ).not.toMatch(new RegExp(`\\b1 (late )?${noun}s\\b`));
      }
    }

    // A screen may not print the same sentence twice, whether the two copies
    // sit in one paragraph or in two.
    const sentences = texts
      .flatMap((text) => text.split(/(?<=[.!?])\s+/))
      .map((sentence) => sentence.trim())
      .filter((sentence) => sentence.length >= 25 && /[.!?]$/.test(sentence));
    const seen = new Map<string, number>();
    for (const sentence of sentences) {
      seen.set(sentence, (seen.get(sentence) ?? 0) + 1);
    }
    const duplicates = Array.from(seen, ([sentence, count]) => ({
      sentence,
      count,
    })).filter((entry) => entry.count > 1);
    expect(duplicates).toEqual([]);
  });
});
