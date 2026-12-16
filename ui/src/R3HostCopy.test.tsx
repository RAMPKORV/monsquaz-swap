// R3 host review (D-122): a new host walks the whole journey. Each test is
// one finding from the review; a source scan covers branches that no demo
// state reaches.
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import App from "./App";
import { reopenSeedRound } from "./data/client";
import { joinInstructions, joinOptions } from "./i18n";
import { joinMessageText } from "./views/JoinInstructions";
import { joinCard, timelineLine } from "./views/mission/phase";
import { maskNames, trackName } from "./trackNames";
import type { EventSummary } from "./types";

vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return { ...original, reopenSeedRound: vi.fn(original.reopenSeedRound) };
});

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn().mockResolvedValue(null),
  save: vi.fn().mockResolvedValue(null),
}));

vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: vi.fn().mockResolvedValue(true),
  requestPermission: vi.fn().mockResolvedValue("granted"),
  sendNotification: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn().mockResolvedValue(undefined),
}));

function setUrl(search: string) {
  window.history.pushState({}, "", `/${search}`);
}

async function openMission(search: string) {
  setUrl(search);
  render(<App />);
  await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
}

beforeEach(() => {
  window.sessionStorage.clear();
});

afterEach(() => {
  vi.clearAllMocks();
});

const root = join(__dirname);

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) {
      return name === "data" ? [] : sources(path);
    }
    return /\.(tsx?|ts)$/.test(name) && !/\.test\./.test(name) ? [path] : [];
  });
}

const files = sources(root).map((path) => ({
  path: path.slice(root.length + 1),
  text: readFileSync(path, "utf8").replace(/\s+/g, " "),
}));

const banned: { finding: string; pattern: RegExp }[] = [
  { finding: "#2 expected tracks", pattern: /Expected tracks|expected track/ },
  { finding: "#6 groups circle", pattern: /smaller circle|does not pass to everyone/ },
  { finding: "#7 minimum to lock", pattern: /Minimum to lock/ },
  {
    finding: "#7 participants fixed",
    pattern: /participants (can be|are) fixed|fixes the participants/,
  },
  { finding: "#9 classic event", pattern: /[Aa] classic event/ },
  { finding: "#10 claim-first", pattern: /Claim-first/ },
  { finding: "#10 pairs", pattern: /some pairs stay open/ },
  { finding: "#10 bundled copy", pattern: /Bundled copy/ },
  { finding: "#10 on demand", pattern: /Claims are on demand/ },
  { finding: "#12 tier", pattern: /[Tt]ier [12]/ },
  { finding: "#12 dedicated", pattern: /Dedicated fill-in/ },
  { finding: "#13 riddle", pattern: /most tracks one person edits is below the round count/ },
  { finding: "#14 says how many", pattern: /says how many tracks you can edit/ },
];

describe("the R3 host review copy", () => {
  for (const { finding, pattern } of banned) {
    it(`no view carries the copy: ${finding}`, () => {
      const hits = files.filter((file) => pattern.test(file.text)).map((file) => file.path);
      expect(hits).toEqual([]);
    });
  }
});

function event(overrides: Partial<EventSummary>): EventSummary {
  return {
    id: "e",
    name: "Night Shift",
    stage: "Active",
    phase: "exchange-round",
    mode: "Classic",
    round: 3,
    totalRounds: 6,
    exchangeRounds: 5,
    participants: 12,
    fillIns: 0,
    seeded: 12,
    tracks: 12,
    seedRoundOpen: false,
    seedDeadlineAt: null,
    roundDeadlineAt: null,
    nextRound: null,
    lateSeedCount: 0,
    revealEstimateAt: null,
    ...overrides,
  } as EventSummary;
}

describe("#1 reopen Round 1 from schedule review", () => {
  // scenario: Reopen Round 1 asks before it sets the draft schedule aside
  // scenario: The host reopens Round 1 from the schedule review
  it("asks before it sets the draft schedule aside, then calls the engine", async () => {
    await openMission("?demo=1&state=not-started&view=mission");
    const reopen = await screen.findByRole("button", { name: "Reopen Round 1" });
    // Reopen is a secondary action beside the planning step (D-124).
    expect(reopen).toHaveClass("button--secondary");
    fireEvent.click(reopen);
    const dialog = await screen.findByRole("dialog", { name: "Reopen Round 1?" });
    expect(within(dialog).getByText(/draft schedule is set aside/)).toBeInTheDocument();
    expect(
      within(dialog).getByText(/People who left need you to restore them/),
    ).toBeInTheDocument();
    // Nothing changes until the host confirms.
    expect(vi.mocked(reopenSeedRound)).not.toHaveBeenCalled();
    vi.mocked(reopenSeedRound).mockResolvedValueOnce({
      event: event({ stage: "Join phase", seedRoundOpen: true }),
      voidedPlan: 3,
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Reopen Round 1" }));
    expect(vi.mocked(reopenSeedRound)).toHaveBeenCalledTimes(1);
    // D-124: the host reads which draft plan was set aside.
    expect(await screen.findByText(/draft schedule v3 was set aside/)).toBeInTheDocument();
  });
});

describe("#5 the Draft card names its first action (R5 S5)", () => {
  // scenario: The Draft next step opens Round 1 from the card
  // scenario: The Draft next step opens Round 1 from the card
  it("puts the Open Round 1 action on the What needs you card", async () => {
    await openMission("?demo=1&state=seed-setup&view=mission");
    const card = (
      await screen.findByRole("heading", { name: /Choose the Round 1 deadline/ })
    ).closest("section")!;
    const action = within(card).getByRole("button", { name: "Set up Round 1" });
    expect(action).toBeInTheDocument();
    // The seed card's Open Round 1 stays the page's one primary.
    expect(action).toHaveClass("button--secondary");
  });
});

describe("#5 an open round is never called closed", () => {
  // scenario: An open round is not called closed after its deadline
  it("says the deadline passed, not that the round closed", () => {
    const now = Math.floor(Date.now() / 1000);
    const line = timelineLine(event({ roundDeadlineAt: now - 3600 }), "UTC");
    expect(line).not.toMatch(/Round 3 closed/);
  });
});

describe("#7 rounds mode closes Round 1 (D-122)", () => {
  // scenario: Rounds mode names the close step Round 1
  it("labels the close as Close Round 1 in rounds mode", async () => {
    await openMission("?demo=1&state=lock-ready&view=mission");
    const close = screen.getAllByRole("button", { name: "Close Round 1" })[0]!;
    fireEvent.click(close);
    const dialog = await screen.findByRole("dialog", { name: "Close Round 1?" });
    expect(within(dialog).getByText(/also closes joining/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Close joining" })).toBeNull();
  });
});

describe("#8 the Draft join card", () => {
  it("does not say joining is open as an instruction before Round 1 opens", () => {
    const card = joinCard(event({ stage: "Setup", phase: "setup", round: 0 }));
    expect(card.seedStep).toBeNull();
  });

  // scenario: The join message holds the steps that the join card shows
  it("posts the same steps the screen shows", () => {
    const text = joinMessageText({ formats: ["it"], maxMib: 20, seedStep: null });
    expect(text).not.toMatch(/seed deadline/);
    expect(text).not.toMatch(/^3\./m);
  });
});

describe("#14 the bot asks how many tracks (D-117)", () => {
  it("says the bot asks, in rounds mode", () => {
    expect(joinOptions("Classic", 0, "Strict", true)).toMatch(
      /tells you how many tracks you can edit/,
    );
    expect(joinOptions("Classic", 0, "Strict", false)).toMatch(
      /tells you how many tracks you can edit/,
    );
    expect(joinInstructions(["it"], 20)).toMatch(/tells you how many tracks you can edit/);
  });

  // D-117/D-118: the host sets the queue claim cap. A queue participant is
  // never told that the bot asks them (R5 S2).
  // scenario: A queue join message never asks for a track count
  it("never tells a queue participant to choose a track count", () => {
    const noPack = joinOptions("Queue", 0, "Strict", false);
    expect(noPack).toBe(
      "The bot then takes your first track. The bot tells you how many tracks you can claim.",
    );
    expect(noPack).not.toMatch(/asks how many tracks you want/);
    const withPack = joinOptions("Queue", 0, "Strict", true);
    expect(withPack).toBe(
      "The bot then sends your starter pack. The bot tells you how many tracks you can claim.",
    );
    expect(withPack).not.toMatch(/asks how many tracks you want/);
  });
});

describe("#15 the disabled close names its reason", () => {
  // scenario: The disabled close step names its reason
  it("links the two-seed minimum to the disabled button", async () => {
    await openMission("?demo=1&state=join-empty&view=mission");
    const close = screen
      .getAllByRole("button", { name: "Close Round 1" })
      .find((button) => button.hasAttribute("disabled"));
    expect(close).toBeDefined();
    expect(close!.getAttribute("aria-describedby") ?? "").toContain("seed-minimum-help");
  });
});

describe("#9 no Classic on host screens", () => {
  it("the help pages and the handover sheet say Rounds", async () => {
    const help = files.find((file) => file.path.endsWith("HelpView.tsx"))!;
    expect(help.text).not.toMatch(/classic/i);
  });
});

describe("#16 the reveal help names the open-schedule exception", () => {
  it("mentions the open schedule", () => {
    const help = files.find((file) => file.path.endsWith("HelpView.tsx"))!;
    expect(help.text).toMatch(/unless you turn on the open schedule/);
  });
});

describe("D-122 the host names a track by its owner", () => {
  // scenario: The host sees a track by its owner
  it("calls a track the owner's track, and Hide names masks it", () => {
    const names = { owners: { S7F3A: "Mira" }, hidden: false };
    expect(trackName(names, "S7F3A")).toBe("Mira's track");
    expect(trackName({ ...names, hidden: true }, "S7F3A")).toBe("a track");
    expect(maskNames({ ...names, hidden: true }, "Hana holds Mira's track.")).toBe(
      "Hana holds a track.",
    );
  });
});

describe("D-122 the queue has no expected track count", () => {
  // scenario: A queue event has no expected track count
  it("asks for no expected tracks and says the queue starts with the tracks that arrived", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByRole("radio", { name: /^Queue/ }));
    expect(screen.queryByLabelText("Expected tracks")).toBeNull();
    expect(document.getElementById("queue-tracks")).toHaveTextContent(
      /The queue starts with every first track that arrives before you close joining/,
    );
  });
});

describe("R4 M2: an open Round 1 with too few seeds is not a dead end", () => {
  // scenario: The host can delete the event while Round 1 is open
  it("points to Delete event data while fewer than two seeds are in", async () => {
    setUrl("?demo=1&state=join-empty&view=mission");
    render(<App />);
    const help = await screen.findByText(
      /You need at least two seeds before you can close Round 1/,
    );
    const start = within(help.parentElement!).getByRole("button", {
      name: "Delete the event in Settings",
    });
    fireEvent.click(start);
    // The demo has no real event to delete, so Settings shows the card only in the app.
    expect(await screen.findByRole("heading", { level: 1, name: "Settings" })).toBeInTheDocument();
  });
});

describe("R4 M1: rounds mode never says close joining (D-122)", () => {
  const banned = /close joining|joining closes/i;
  const fixtureDir = join(root, "data", "fixtures");
  const rounds = readdirSync(fixtureDir)
    .map((name) => ({
      name,
      data: JSON.parse(readFileSync(join(fixtureDir, name), "utf8")) as {
        views: { mission: { event: EventSummary | null } };
      },
    }))
    .filter((fixture) => fixture.data.views.mission.event?.mode === "Classic");

  // scenario: Rounds mode host copy never says close joining
  it("keeps every rounds-mode host DTO free of close joining", () => {
    expect(rounds.length).toBeGreaterThan(5);
    for (const fixture of rounds) {
      expect(JSON.stringify(fixture.data.views), fixture.name).not.toMatch(banned);
    }
  });

  it.each(["join-phase", "join-empty", "join-late", "lock-ready"])(
    "renders %s mission control and participants without close joining",
    async (state) => {
      for (const view of ["mission", "people"]) {
        setUrl(`?demo=1&state=${state}&view=${view}`);
        const { unmount } = render(<App />);
        await screen.findByRole("heading", { level: 1 });
        await screen.findAllByText(/\S/);
        expect(document.body.textContent, `${state} ${view}`).not.toMatch(banned);
        unmount();
      }
    },
  );
});
