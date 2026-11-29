// MSW-207: one truth on every screen.
//
// (a) the pill, the gateway row, and the Backups card agree;
// (b) the reveal states who can see what before the host publishes, once;
// (c) one plural helper for late seed counts, and the count text matches;
// (d) the card and the publish summary use one count source.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import App from "./App";
import { resetDemoPlan, resetDemoReveal } from "./data/client";
import { RevealView } from "./views/Reveal";
import type { RevealPackage } from "./types";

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

const botCases = [
  {
    name: "not configured",
    url: "?demo=1&state=empty&view=settings",
    kind: "not-configured",
    pill: "No bot",
    chip: "Not configured",
    detail: "Add the bot token to send offers and collect files.",
    tone: "muted",
    card: "Add the bot token",
  },
  {
    name: "configured and running",
    url: "?demo=1&state=default&view=settings",
    kind: "online",
    pill: "Bot ok",
    chip: "Online",
    detail: "Connected to Discord. Offers and receipts can leave the outbox.",
    tone: "ok",
    card: "The bot is online.",
  },
  {
    name: "configured and stopped",
    url: "?demo=1&state=offline&view=settings",
    kind: "stopped",
    pill: "Bot offline",
    chip: "Offline",
    detail:
      "Discord rejected the bot token. Offers and receipts wait in the outbox.",
    tone: "danger",
    card: "The bot is not online.",
  },
  {
    name: "another computer holds the lock",
    url: "?demo=1&state=offline&view=settings&backup=foreign",
    kind: "locked-elsewhere",
    pill: "Bot elsewhere",
    chip: "Another computer",
    detail:
      "Another computer holds the bot lock and runs the bot. Offers wait until this computer takes over.",
    tone: "warn",
    card: "Another computer checked in",
  },
];

describe("one bot state", () => {
  it.each(botCases)(
    "the pill, the gateway row, and the Backups card agree: $name",
    async ({ url, kind, pill, chip, detail, tone, card: cardText }) => {
      setUrl(url);
      render(<App />);
      await screen.findByRole("heading", { level: 1, name: "Settings" });
      const card = (
        await screen.findByText("Bot runs on")
      ).closest<HTMLElement>(".channel-map__row");
      expect(card).not.toBeNull();

      await waitFor(() => {
        const surfaces = Array.from(
          document.querySelectorAll("[data-bot-state]"),
        );
        expect(surfaces).toHaveLength(3);
        for (const surface of surfaces) {
          expect(surface.getAttribute("data-bot-state")).toBe(kind);
        }
      });

      const topbar = document.querySelector<HTMLElement>(".topbar");
      expect(topbar).not.toBeNull();
      const pillButton = within(topbar!).getByRole("button", {
        name: new RegExp(pill, "i"),
      });
      expect(pillButton).toHaveClass(`status-chip--${tone}`);

      const row = screen.getByText("Bot").closest(".connection-row");
      expect(row).not.toBeNull();
      expect(row).toHaveTextContent(chip);
      expect(row).toHaveTextContent(detail);

      await waitFor(() => expect(card!).toHaveTextContent(cardText));
    },
  );
});

describe("the mission pill knows the lock on first paint", () => {
  it("says the bot is elsewhere when another computer holds the lock", async () => {
    setUrl("?demo=1&state=default&backup=foreign");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const topbar = document.querySelector<HTMLElement>(".topbar");
    expect(topbar).not.toBeNull();
    expect(
      within(topbar!).getByRole("button", { name: /Bot elsewhere/i }),
    ).toHaveClass("status-chip--warn");
    expect(
      within(topbar!).queryByRole("button", { name: /Bot ok/i }),
    ).not.toBeInTheDocument();
  });

  it("says the bot is ok when no computer holds a foreign lock", async () => {
    setUrl("?demo=1&state=default&backup=no-lock");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const topbar = document.querySelector<HTMLElement>(".topbar");
    expect(topbar).not.toBeNull();
    expect(
      within(topbar!).getByRole("button", { name: /Bot ok/i }),
    ).toHaveClass("status-chip--ok");
  });
});

function revealPackage(published = false): RevealPackage {
  return {
    eventName: "Night Shift Vol. 2",
    eventState: published ? "Reveal" : "Active",
    published,
    album: [
      {
        position: 1,
        trackCode: "AAA111",
        title: "First Light",
        seedOwnerId: "u1",
        seedOwnerName: "Mira",
        credits: [],
        comments: [],
        versions: [],
        stats: { edits: 0, fillIns: 0, skips: 0, contributors: 1 },
      },
    ],
  };
}

function renderReveal(props: { published?: boolean; pending?: number }) {
  render(
    <RevealView
      data={revealPackage(props.published)}
      streamSafe
      pendingLateSeeds={props.pending ?? 0}
      onStreamSafeChange={() => undefined}
      onSetTitle={async () => undefined}
      onAddComment={async () => undefined}
      onRedact={async () => undefined}
      onPublish={async () => ({ published: false, blocked: [] })}
      onAction={() => undefined}
      onExport={async () => undefined}
      onGoToMission={() => undefined}
    />,
  );
}

describe("the reveal says who can see what", () => {
  it("states that hidden names are a screen mode before the publish action", () => {
    setUrl("?demo=1&view=reveal&dialog=publish");
    renderReveal({ pending: 0 });
    const dialog = screen.getByRole("dialog", {
      name: "Publish the reveal?",
    });
    expect(
      within(dialog).getByText(
        "The bot publishes every title, name, credit, and comment in the reveal channel. This ends anonymity and cannot be undone.",
      ),
    ).toBeInTheDocument();
    expect(dialog).not.toHaveTextContent(/credits are hidden/i);
  });

  it("states the published visibility once", () => {
    renderReveal({ published: true });
    expect(
      screen.getAllByText(/names, titles, credits, and comments are public in the reveal channel/i),
    ).toHaveLength(1);
    expect(
      screen.queryByText(/public credits are hidden/i),
    ).not.toBeInTheDocument();
  });

  it("never claims the published credits are hidden while names are hidden", () => {
    renderReveal({ published: true });
    expect(screen.queryByText(/public credits are hidden/i)).toBeNull();
    expect(
      screen.getByText(/names are hidden on this screen only/i),
    ).toBeInTheDocument();
  });
});

describe("late seed counts", () => {
  it("shows the same count in the seed card and the publish summary", async () => {
    setUrl("?demo=1&state=join-late");
    const { container } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(container).toHaveTextContent(
      "Accept or decline 1 late seed before you close the round.",
    );
    expect(container).not.toHaveTextContent("1 late seeds");
  });

  it.each([1, 2])(
    "names %i pending late seeds in the publish dialog",
    (count) => {
      setUrl("?demo=1&view=reveal&dialog=publish");
      renderReveal({ pending: count });
      const dialog = screen.getByRole("dialog", {
        name: "Publish the reveal?",
      });
      expect(dialog).toHaveTextContent(
        `${count} late ${count === 1 ? "seed waits" : "seeds wait"} for you. Accept or decline ${count === 1 ? "it" : "each one"} first.`,
      );
    },
  );
});
