// R7 host review follow-ups (D-126 and the host findings). Each test names
// the state that the newcomer met and the sentence or control that replaces
// it.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import App from "./App";
import { loadRevealPackage, resetDemoPlan, resetDemoReveal, stopQueueEvent } from "./data/client";
import { resetDemoEvent } from "./data/demoStore";

vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return {
    ...original,
    loadRevealPackage: vi.fn(original.loadRevealPackage),
    stopQueueEvent: vi.fn(original.stopQueueEvent),
  };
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

/** Collect the 30 s polls so a test can run one refresh by hand. */
function capturePolls() {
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
  return { polls, spy };
}

async function runPolls(polls: Array<() => void>) {
  await act(async () => {
    for (const poll of polls) {
      poll();
    }
    await Promise.resolve();
  });
}

beforeEach(() => {
  window.sessionStorage.clear();
  resetDemoReveal();
  resetDemoPlan();
  resetDemoEvent();
  vi.mocked(stopQueueEvent).mockClear();
  vi.mocked(loadRevealPackage).mockClear();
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

describe("Hide names tells the truth on every host screen", () => {
  // scenario: Hide names never says the host can see who made what
  it("replaces the privacy line on Mission control and Participants", async () => {
    setUrl("?demo=1&state=default");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const topbar = document.querySelector<HTMLElement>(".topbar")!;
    fireEvent.click(within(topbar).getByRole("button", { name: "Hide names" }));
    const main = document.querySelector<HTMLElement>("main")!;
    expect(
      within(main).getByText("Names are hidden for screen sharing. The app says “a track”."),
    ).toBeInTheDocument();
    expect(main.textContent ?? "").not.toContain("You can see who made what.");

    fireEvent.click(
      within(screen.getByRole("navigation", { name: "Event" })).getByRole("button", {
        name: "Participants",
      }),
    );
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    expect(main.textContent ?? "").toContain(
      "Seed owner names are hidden in track lines. Participant names stay visible on this page, so do not share it.",
    );
    expect(main.textContent ?? "").not.toContain("You can see who made what.");
  });
});

describe("the stopped queue keeps the title deadline and its open turns", () => {
  // scenario: The queue stop keeps the title deadline on Mission control
  it("keeps a line that names the final editors' deadline", async () => {
    setUrl("?demo=1&state=queue&view=mission&queueStopped=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    const main = document.querySelector<HTMLElement>("main")!;
    expect(main.textContent ?? "").toMatch(/Queue stopped · final editors have until/);
    expect(main.textContent ?? "").not.toContain("Queue done");
  });

  // scenario: The title window ends and the host may publish
  it("says the title window ended after 24 hours and the host may publish", async () => {
    setUrl("?demo=1&state=queue&view=mission&queueStopped=1&titleWindow=passed");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    const main = document.querySelector<HTMLElement>("main")!;
    expect(main.textContent ?? "").toMatch(/the title window ended at .*\. You can publish\./);
  });

  // scenario: The title window ends and the host may publish
  it("keeps the ended title window on the reveal page", async () => {
    setUrl("?demo=1&state=queue&view=reveal&queueStopped=1&titleWindow=passed&stream=0");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    expect(await screen.findByText(/The title window ended/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Publish reveal" })).toBeEnabled();
  });

  // scenario: The host can stop a paused queue
  it("offers Stop the queue in the paused banner", async () => {
    setUrl("?demo=1&state=queue&view=mission&paused=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    const banner = document.querySelector<HTMLElement>(".pause-banner")!;
    expect(within(banner).getByRole("button", { name: "Stop the queue" })).toBeInTheDocument();
  });

  // scenario: A stopped queue with open turns names them before the reveal
  it("keeps Publish off and names the open turns on the reveal page", async () => {
    setUrl("?demo=1&state=queue&view=reveal&queueStopped=1&stream=0");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    const gate = (
      await screen.findByText(/The queue is stopped\./, { selector: ".reveal-gate *" })
    ).closest(".reveal-gate") as HTMLElement;
    expect(gate.textContent ?? "").toContain("The queue is stopped.");
    expect(gate.textContent ?? "").toContain("Publish opens when the last open turn ends.");
    expect(gate.textContent ?? "").not.toContain("still running");
    expect(screen.getByRole("button", { name: "Publish reveal" })).toBeDisabled();
    // The queue is already stopped, so no second Stop is offered.
    expect(screen.queryByRole("button", { name: "Stop the queue" })).toBeNull();
    const blockers = document.getElementById("publish-blockers")!;
    expect(blockers.textContent ?? "").toMatch(/still needs a turn/);
  });

  // scenario: The promoted queue blocker card offers Stop the queue
  it("puts Stop in the top banner and says the paused clock waits", async () => {
    setUrl("?demo=1&state=queue&view=reveal&paused=1&stream=0");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    const gate = (
      await screen.findByText(/The event is paused/, { selector: ".reveal-gate *" })
    ).closest(".reveal-gate") as HTMLElement;
    expect(gate.textContent ?? "").toContain("The event is paused");
    expect(gate.textContent ?? "").toContain("every deadline waits");
    expect(within(gate).getByRole("button", { name: "Stop the queue" })).toBeInTheDocument();
  });

  // R10 #3: the reveal page shares the stop dialog, so its link must open
  // nothing before the queue starts.
  // scenario: The stop dialog opens nothing before the queue starts
  it("opens no stop dialog from the reveal link before the queue starts", async () => {
    setUrl("?demo=1&state=queue&view=reveal&queueBeforeStart=1&dialog=stop-queue&stream=0");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    expect(screen.queryByRole("dialog", { name: "Stop the queue?" })).toBeNull();
  });

  it("opens the stop dialog from the link when the queue can stop", async () => {
    setUrl("?demo=1&state=queue&view=reveal&dialog=stop-queue&stream=0");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    expect(await screen.findByRole("dialog", { name: "Stop the queue?" })).toBeInTheDocument();
  });

  // R12 #1: a link request that could not stop the queue must be cleared, or
  // a later start opens the destructive dialog without a click. The 30 s
  // poll is the real refresh path; the test runs it once by hand.
  // scenario: A start clears a pre-start stop link on Mission control
  it("clears a pre-start stop link before a later start on Mission control", async () => {
    const { polls, spy } = capturePolls();
    try {
      setUrl("?demo=1&state=queue&view=mission&queueBeforeStart=1&dialog=stop-queue");
      render(<App />);
      await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
      expect(screen.queryByRole("dialog", { name: "Stop the queue?" })).toBeNull();
      expect(polls.length).toBeGreaterThan(0);

      setUrl("?demo=1&state=queue&view=mission");
      await runPolls(polls);
      await screen.findByRole("button", { name: "Stop the queue" });
      expect(screen.queryByRole("dialog", { name: "Stop the queue?" })).toBeNull();
    } finally {
      spy.mockRestore();
    }
  });

  // scenario: A start clears a pre-start stop link on the reveal page
  it("clears a pre-start stop link before a later start on the reveal page", async () => {
    const { polls, spy } = capturePolls();
    try {
      setUrl("?demo=1&state=queue&view=reveal&queueBeforeStart=1&dialog=stop-queue&stream=0");
      render(<App />);
      await screen.findByRole("heading", { level: 1, name: "Reveal show" });
      expect(screen.queryByRole("dialog", { name: "Stop the queue?" })).toBeNull();
      expect(polls.length).toBeGreaterThan(0);

      setUrl("?demo=1&state=queue&view=reveal&stream=0");
      await runPolls(polls);
      await screen.findByText(/The queue is still running/, { selector: ".reveal-gate *" });
      expect(screen.queryByRole("dialog", { name: "Stop the queue?" })).toBeNull();
    } finally {
      spy.mockRestore();
    }
  });

  // R13: the refused link must not survive a remount or reload. The first
  // mount drops `dialog=stop-queue`, so a later mount on a started queue has
  // no request to honour.
  // scenario: A remount after the queue starts keeps the refused stop link closed
  it("drops a refused stop link so a remount after the start opens nothing", async () => {
    setUrl("?demo=1&state=queue&view=mission&queueBeforeStart=1&dialog=stop-queue");
    const first = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    expect(screen.queryByRole("dialog", { name: "Stop the queue?" })).toBeNull();
    await waitFor(() => expect(window.location.search).not.toContain("dialog=stop-queue"));
    first.unmount();

    const started = new URLSearchParams(window.location.search);
    started.delete("queueBeforeStart");
    window.history.pushState({}, "", `/?${started.toString()}`);
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    expect(screen.queryByRole("dialog", { name: "Stop the queue?" })).toBeNull();
  });

  it("drops a refused reveal stop link so a remount opens nothing", async () => {
    setUrl("?demo=1&state=queue&view=reveal&queueBeforeStart=1&dialog=stop-queue&stream=0");
    const first = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    expect(screen.queryByRole("dialog", { name: "Stop the queue?" })).toBeNull();
    await waitFor(() => expect(window.location.search).not.toContain("dialog=stop-queue"));
    first.unmount();

    const started = new URLSearchParams(window.location.search);
    started.delete("queueBeforeStart");
    window.history.pushState({}, "", `/?${started.toString()}`);
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    await screen.findByText(/The queue is still running/, { selector: ".reveal-gate *" });
    expect(screen.queryByRole("dialog", { name: "Stop the queue?" })).toBeNull();
  });
});

describe("the paused queue stop toast", () => {
  // scenario: The paused stop toast names no absolute title deadline
  it("omits the absolute time and says the deadline moves with the resume", async () => {
    vi.mocked(stopQueueEvent).mockResolvedValueOnce({
      tracksOut: 1,
      openTurns: 1,
      titlesAsked: 2,
      titleDueAt: 1_800_000_000,
      alreadyStopped: false,
    } as never);
    setUrl("?demo=1&state=queue&view=mission&paused=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    const banner = document.querySelector<HTMLElement>(".pause-banner")!;
    fireEvent.click(within(banner).getByRole("button", { name: "Stop the queue" }));
    const dialog = screen.getByRole("dialog", { name: "Stop the queue?" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Stop the queue" }));
    const toast = await screen.findByText(/Queue stopped\./);
    expect(toast).toHaveTextContent(
      "2 final editors were asked to name a track. The title deadline moves with the resume.",
    );
    expect(toast).not.toHaveTextContent(" by ");
  });
});

describe("the Queue page is a real page", () => {
  // scenario: The Queue page offers the queue actions
  it("names a stopped queue and drops the running-batch claim", async () => {
    setUrl("?demo=1&state=queue&view=plan&queueStopped=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Queue" });
    const main = document.querySelector<HTMLElement>("main")!;
    expect(main.textContent ?? "").toMatch(/Queue stopped/);
    expect(main.textContent ?? "").toContain("Final editors have until");
    expect(main.textContent ?? "").not.toContain("The queue sends each batch by itself");
    expect(screen.queryByRole("button", { name: "Send now" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Stop the queue" })).toBeNull();
    expect(screen.getByRole("button", { name: "Open reveal preview" })).toBeInTheDocument();
  });
});

describe("the queue setup after the queue starts", () => {
  // scenario: The claim window locks when the event starts
  it("keeps the claim window editable after joining closes and locks it at the start", async () => {
    setUrl("?demo=1&view=setup&state=not-started&mode=Queue");
    const first = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.getByLabelText("Claim window")).toBeEnabled();
    first.unmount();

    setUrl("?demo=1&view=setup&state=queue");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.getByLabelText("Claim window")).toBeDisabled();
  });

  // scenario: Queue setup names the claim and edit windows, not Round 1
  it("says both windows stay after joining closes and lock at the start", async () => {
    setUrl("?demo=1&view=setup&state=queue");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const main = document.querySelector<HTMLElement>("main")!;
    expect(main.textContent ?? "").toContain("claim and edit windows are read-only");
    expect(main.textContent ?? "").not.toContain("still change the claim and edit windows");
    expect(main.textContent ?? "").not.toMatch(/round lengths/);
  });
});

describe("the pack review after the start", () => {
  // scenario: The pack review ask is disabled after the start and names a real control
  it("says keep the seed or remove the person, not reopen the step", async () => {
    setUrl("?demo=1&state=queue&packReview=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    const packRow = screen.getByText("Pack review").closest("li");
    if (packRow) {
      fireEvent.click(
        within(packRow as HTMLElement).getByRole("button", {
          name: /^(Open|Needs your decision):/,
        }),
      );
    }
    expect(
      (
        await screen.findAllByText(
          "The queue has started. Keep the seed, or remove them from the swap.",
        )
      ).length,
    ).toBeGreaterThan(0);
    const main = document.querySelector<HTMLElement>("main")!;
    expect(main.textContent ?? "").not.toContain("Reopen joining before you ask for a new seed.");
  });
});

describe("the People banner and the paused clock", () => {
  // scenario: The People open schedule banner names the queue history
  it("says a queue event shows who edited what so far", async () => {
    setUrl("?demo=1&state=queue&view=people&openSchedule=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    const main = document.querySelector<HTMLElement>("main")!;
    expect(main.textContent ?? "").toContain("Participants see who edited what so far");
    expect(main.textContent ?? "").not.toContain("full matrix");
    expect(main.textContent ?? "").not.toContain("full mapping");
  });

  // scenario: A paused event shows no expired due time
  it("puts the stopped queue's title window on hold while paused", async () => {
    setUrl("?demo=1&state=queue&view=reveal&paused=1&queueStopped=1&queuePaused=1&stream=0");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    expect(
      await screen.findByText(
        "The title window waits until you resume the event in Mission control.",
      ),
    ).toBeInTheDocument();
  });

  // scenario: A paused event shows no expired due time
  it("reads a holding due time as on hold while the event is paused", async () => {
    setUrl("?demo=1&state=default&view=people&paused=1&turn=holding");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    const main = document.querySelector<HTMLElement>("main")!;
    expect(main.textContent ?? "").toContain("Due time on hold until you resume");
    expect(main.textContent ?? "").not.toMatch(/Due \d/);
  });
});

describe("the reveal refresh after a stop", () => {
  // scenario: The reveal gate refreshes as soon as the queue stops
  it("loads the reveal package again without waiting for the 30 s poll", async () => {
    setUrl("?demo=1&state=queue&view=reveal&stream=0");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    await waitFor(() => expect(vi.mocked(loadRevealPackage)).toHaveBeenCalled());
    const gate = (
      await screen.findByText(/The queue is still running/, { selector: ".reveal-gate *" })
    ).closest(".reveal-gate") as HTMLElement;
    vi.mocked(loadRevealPackage).mockClear();
    fireEvent.click(within(gate).getByRole("button", { name: "Stop the queue" }));
    const dialog = screen.getByRole("dialog", { name: "Stop the queue?" });
    expect(dialog).toHaveTextContent("24 hours");
    fireEvent.click(within(dialog).getByRole("button", { name: "Stop the queue" }));

    expect(vi.mocked(stopQueueEvent)).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(vi.mocked(loadRevealPackage)).toHaveBeenCalled());
  });
});
