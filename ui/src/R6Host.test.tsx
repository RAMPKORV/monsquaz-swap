// R6 host review follow-ups (D-125). Each test names the state that the
// newcomer met and the sentence or control that must replace it.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import App from "./App";
import { stopQueueEvent } from "./data/client";
import { resetDemoPlan, resetDemoReveal } from "./data/client";
import { resetDemoEvent } from "./data/demoStore";

vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return {
    ...original,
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

beforeEach(() => {
  window.sessionStorage.clear();
  resetDemoReveal();
  resetDemoPlan();
  resetDemoEvent();
  vi.mocked(stopQueueEvent).mockClear();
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

describe("Stop the queue (D-125)", () => {
  // scenario: The host stops a running queue
  it("confirms once from mission control and names what stops", async () => {
    vi.mocked(stopQueueEvent).mockResolvedValueOnce({
      tracksOut: 4,
      openTurns: 2,
      titlesAsked: 1,
      titleDueAt: null,
      alreadyStopped: false,
    } as never);
    setUrl("?demo=1&static=1&state=queue");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    fireEvent.click(screen.getByRole("button", { name: "Stop the queue" }));
    const dialog = screen.getByRole("dialog", { name: "Stop the queue?" });
    expect(dialog).toHaveTextContent("The bot sends no more offers and starts no new batch.");
    expect(dialog).toHaveTextContent("Open offers and claimed turns finish.");
    expect(dialog).toHaveTextContent(/tracks? (?:is|are) still out now/);
    fireEvent.click(within(dialog).getByRole("button", { name: "Stop the queue" }));
    expect(vi.mocked(stopQueueEvent)).toHaveBeenCalledTimes(1);
    // D-127: the open-turn count is not the tracks-still-out count.
    const toast = await screen.findByText(/Queue stopped\./);
    expect(toast).toHaveTextContent("2 open turns finish.");
    expect(toast).toHaveTextContent("4 tracks were not finished.");
    expect(toast).not.toHaveTextContent("4 tracks were still out");
  });

  // scenario: The promoted queue blocker card offers Stop the queue
  it("offers the same confirmation on the blocked reveal card", async () => {
    setUrl("?demo=1&static=1&state=queue&view=reveal&stream=0");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    const stop = await screen.findByRole("button", { name: "Stop the queue" });
    fireEvent.click(stop);
    const dialog = screen.getByRole("dialog", { name: "Stop the queue?" });
    expect(dialog).toHaveTextContent("Open offers and claimed turns finish.");
    fireEvent.click(within(dialog).getByRole("button", { name: "Keep the queue running" }));
    expect(screen.queryByRole("dialog", { name: "Stop the queue?" })).toBeNull();
    expect(vi.mocked(stopQueueEvent)).not.toHaveBeenCalled();
  });

  it("opens the stop dialog from the mission link when the queue can stop", async () => {
    setUrl("?demo=1&static=1&state=queue&dialog=stop-queue");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    expect(await screen.findByRole("dialog", { name: "Stop the queue?" })).toBeInTheDocument();
  });
});

describe("away dates after the lock (D-125)", () => {
  // scenario: Away dates are not offered after the lock
  it("points a running event at Pause offers and never says regenerate", async () => {
    setUrl("?demo=1&static=1&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    const away = screen.getByRole("menuitem", { name: /^Away dates \(before the lock\)/ });
    expect(away).toBeDisabled();
    expect(
      screen.getByText(/Use Pause offers to hold this person's offers now/),
    ).toBeInTheDocument();
    expect(screen.queryByRole("menuitem", { name: "Away dates (auto-resume)" })).toBeNull();
  });

  // D-126: away dates are refused after the roster lock, so Schedule review
  // offers no form. The review-only scenario and its plan line are gone.
  // scenario: Away dates are not offered in Schedule review
  it("does not offer away dates in Schedule review", async () => {
    setUrl("?demo=1&static=1&view=people&state=not-started");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    expect(
      screen.getByRole("menuitem", { name: /^Away dates \(before the lock\)/ }),
    ).toBeDisabled();
    expect(screen.queryByRole("menuitem", { name: "Away dates (auto-resume)" })).toBeNull();
    expect(screen.queryByRole("dialog", { name: /Away dates/ })).toBeNull();
  });
});

describe("names and copy on person rows", () => {
  // scenario: Recent activity never repeats the actor
  it("never prints Participant Participant ready", async () => {
    setUrl("?demo=1&static=1&state=queue");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    const activity = document.querySelector(".activity-list") as HTMLElement;
    expect(activity.textContent ?? "").toContain("Participant ready");
    expect(activity.textContent ?? "").not.toMatch(/Participant Participant/);
  });

  // scenario: Hide names keeps each pack review row distinct
  it("keeps the pack review rows distinct while names are hidden", async () => {
    setUrl("?demo=1&static=1&state=queue&packReview=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    const topbar = document.querySelector<HTMLElement>(".topbar")!;
    fireEvent.click(within(topbar).getByRole("button", { name: "Hide names" }));
    const packRows = Array.from(document.querySelectorAll<HTMLElement>(".queue-row")).filter(
      (row) => (row.textContent ?? "").includes("Pack review"),
    );
    if (packRows.length > 0) {
      expect(packRows[0]!.textContent ?? "").toContain("2 people");
      expect(packRows[0]!.textContent ?? "").not.toMatch(/A person, A person/);
      fireEvent.click(
        within(packRows[0]!).getByRole("button", { name: /^(Open|Needs your decision):/ }),
      );
    } else {
      // The pack review owns the next-call card, so its per-person rows show
      // without opening a row.
    }
    expect(await screen.findByText(/the first person/)).toBeInTheDocument();
    expect(screen.getByText(/the second person/)).toBeInTheDocument();
    expect(document.querySelector("main")?.textContent ?? "").not.toMatch(/A person, A person/);
  });
});

describe("setup copy for a queue event", () => {
  // scenario: Queue setup names the claim and edit windows, not Round 1
  it("names the claim and edit windows and when both lock", async () => {
    setUrl("?demo=1&static=1&view=setup&state=seed-setup&mode=Queue&step=review");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const main = document.querySelector("main") as HTMLElement;
    expect(main.textContent ?? "").toContain("claim and edit windows");
    expect(main.textContent ?? "").toContain("Both windows lock when you start the queue");
    expect(main.textContent ?? "").not.toMatch(/round lengths/);
  });

  // D-125/D-126: a pack can go up only before joining opens.
  // scenario: Queue setup adds the pack before opening joining
  it("says the pack goes up before opening joining and the bot posts it", async () => {
    setUrl("?demo=1&static=1&view=setup&step=review&state=seed-setup&mode=Queue");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const main = document.querySelector("main") as HTMLElement;
    // D-149: the advanced files block states facts only. The pack rule lives
    // with the pack readiness row.
    expect(main.textContent ?? "").toContain("before you open joining");
    expect(main.textContent ?? "").not.toContain(
      "Upload one on mission control before you close joining",
    );
    expect(main.textContent ?? "").not.toMatch(/before Round 1 opens/);
    expect(main.textContent ?? "").toContain("The bot posts it in the announcement channel");
  });

  // scenario: A queue open schedule shows who edited what so far
  it("says the open schedule shows who edited what so far", async () => {
    setUrl("?demo=1&static=1&view=setup&state=seed-setup&mode=Queue");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.change(screen.getByLabelText("Schedule visibility"), {
      target: { value: "Open" },
    });
    expect(
      screen.getByText(/people see a live list of who edited what so far/i),
    ).toBeInTheDocument();
  });
});

describe("the reopen field and the first run", () => {
  // scenario: The reopen field holds the future deadline
  it("labels the reopen field as the new deadline", async () => {
    setUrl("?demo=1&static=1&state=not-started");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(screen.getByLabelText("New Round 1 deadline")).toBeInTheDocument();
    expect(screen.getByText(/Used only if you reopen Round 1/)).toBeInTheDocument();
  });

  // scenario: First run makes the starter pack optional
  it("says the starter pack can wait", async () => {
    setUrl("?demo=1&static=1&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Set up Monsquaz Swap" });
    expect(
      screen.getByText(
        "Choose the name and the event shape. Add a starter pack later if you want one. Then people join by sending one track.",
      ),
    ).toBeInTheDocument();
  });
});
