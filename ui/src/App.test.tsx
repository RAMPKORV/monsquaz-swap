import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import App, { lifecycleState, toastTone } from "./App";
import { openUrl } from "@tauri-apps/plugin-opener";
import { demoMissionControl } from "./data/demo";
import {
  loadRevealPackage,
  resetDemoPlan,
  resetDemoReveal,
  sendTestNotification,
} from "./data/client";

// Keep every client call real, except that a test can make the notification
// test succeed or fail on demand.
vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return {
    ...original,
    sendTestNotification: vi.fn(original.sendTestNotification),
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
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: {
      writeText: vi.fn().mockResolvedValue(undefined),
    },
  });
  setUrl("?demo=1");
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

describe("App", () => {
  it("loads the demo reveal package", async () => {
    setUrl("?demo=1");
    const packageData = await loadRevealPackage("default");
    expect(packageData?.album).toHaveLength(12);
  });

  // scenario: The host sees one next call
  it("shows the mission control next action", async () => {
    render(<App />);
    expect(
      await screen.findByRole("heading", {
        level: 1,
        name: "Night Shift Vol. 2",
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("heading", {
        name: "Track SP6SB8 passed its deadline",
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Extend 6 hours" }),
    ).toBeInTheDocument();
  });

  // scenario: The host sees the round numbering
  it("shows the domain round numbering", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(screen.getByText("R01 SEEDS")).toBeInTheDocument();
    expect(screen.getByText("R02")).toBeInTheDocument();
    expect(screen.getByText("R04–R12")).toBeInTheDocument();
    expect(screen.getByText(/8\/12 · 2 working · 1 offered · 1 gap/)).toBeInTheDocument();
  });

  it("shows the reveal estimate as an estimate", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(screen.getByText("Reveal estimate")).toBeInTheDocument();
    expect(screen.getByText(/^About \w{3} \d{1,2} \w{3}$/)).toBeInTheDocument();
  });

  it("carries the target into the fill-in action", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(
      screen.getByRole("button", { name: /Open: Track SV76T6 needs a fill-in/ }),
    );
    fireEvent.click(
      screen.getByRole("button", { name: "Appoint a fill-in" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Assign a fill-in",
    });
    expect(within(dialog).getByText("SV76T6")).toBeInTheDocument();
    expect(within(dialog).getByText("Round")).toBeInTheDocument();
    expect(
      within(dialog).queryByLabelText("Track code"),
    ).not.toBeInTheDocument();
    expect(within(dialog).queryByLabelText("Round")).not.toBeInTheDocument();
    expect(
      within(dialog).queryByRole("button", { name: "Find people" }),
    ).not.toBeInTheDocument();
    expect(within(dialog).queryByText(/claim window/)).not.toBeInTheDocument();
    expect(
      await within(dialog).findByRole("button", { name: "Offer to Tove" }),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("Default")).toBeInTheDocument();
    expect(
      within(dialog).getByText(
        /The later of the round deadline and the fill-in edit window/,
      ),
    ).toBeInTheDocument();
  });

  // scenario: The decision queue is empty
  it("shows the calm empty queue line", async () => {
    setUrl("?demo=1&state=quiet");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(
      screen.getByText(/Nothing needs you\. R03 closes/),
    ).toBeInTheDocument();
  });

  // scenario: Mission control names the next round as the host task
  it("opens the next round from mission control", async () => {
    setUrl("?demo=1&state=round-ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(
      screen.getByText("R04 is ready. Open it when you are."),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Nothing needs you/)).not.toBeInTheDocument();
    const primary = screen.getByRole("button", { name: "Open Round 4" });
    expect(primary).toHaveClass("button--primary");
    fireEvent.click(screen.getByRole("button", { name: "Open Round 4" }));
    expect(await screen.findByText(/Round 4 opened/i)).toBeInTheDocument();
  });

  it("locks the roster from mission control", async () => {
    setUrl("?demo=1&state=lock-ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(
      screen.getByRole("button", { name: "Close seed round and lock roster" }),
    );
    const dialog = await screen.findByRole("dialog", { name: "Close the seed round?" });
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Close and lock roster" }),
    );
    expect(await screen.findByText(/Seed round closed\./i)).toBeInTheDocument();
  });

  // scenario: Mission control leads to the reveal after the last round
  it("reveals the event from mission control", async () => {
    setUrl("?demo=1&state=reveal-ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Reveal event" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Reveal the event?",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Reveal event" }));
    expect(await screen.findByText(/Reveal recorded/i)).toBeInTheDocument();
  });

  it("shows the gateway failure in settings", async () => {
    setUrl("?demo=1&state=offline&view=settings");
    render(<App />);
    expect(
      await screen.findByText(/Discord rejected the bot token/i),
    ).toBeInTheDocument();
    expect(screen.getAllByText("Offline").length).toBeGreaterThan(0);
  });

  it("reviews an extension decision", async () => {
    setUrl("?demo=1&state=default");
    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", {
        name: /Open: Priya asked for 6 more hours/,
      }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Approve 6 hours" }),
    );
    expect(
      await screen.findByText(/host action “approve”/i),
    ).toBeInTheDocument();
  });

  it("confirms a missed turn before it changes seen state", async () => {
    setUrl("?demo=1&state=default");
    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Mark turn missed" }),
    );
    const confirm = await screen.findByRole("dialog", {
      name: "Mark the turn missed?",
    });
    expect(document.activeElement).toHaveTextContent("Keep waiting");
    fireEvent.click(
      within(confirm).getByRole("button", { name: "Keep waiting" }),
    );
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Mark turn missed" }));
    fireEvent.click(
      within(
        await screen.findByRole("dialog", { name: "Mark the turn missed?" }),
      ).getByRole("button", { name: "Mark turn missed" }),
    );
    expect(
      await screen.findByText(/host action “missed”/i),
    ).toBeInTheDocument();
  });

  // scenario: The reveal opens stream-safe
  it("starts stream-safe and confirms before showing names", async () => {
    setUrl("?demo=1&view=reveal");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    const toggle = screen.getByRole("button", { name: /Show names|Hide names/ });
    expect(toggle).toHaveTextContent("Show names");
    expect(screen.getByText(/seeded by Seed owner/)).toBeInTheDocument();
    expect(screen.queryByText("Host tools")).not.toBeInTheDocument();
    expect(screen.queryByText("Zeynep")).not.toBeInTheDocument();
    fireEvent.click(toggle);
    const dialog = await screen.findByRole("dialog", {
      name: "Show names on screen?",
    });
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Show names" }),
    );
    expect(screen.getByText(/seeded by Zeynep/)).toBeInTheDocument();
    expect(screen.getByText("Host tools")).toBeInTheDocument();
    expect(toggle).toHaveTextContent("Hide names");
    fireEvent.click(toggle);
    expect(screen.getByText(/seeded by Seed owner/)).toBeInTheDocument();
    expect(toggle).toHaveTextContent("Show names");
  });

  it("keeps the full event name in the topbar title", async () => {
    setUrl("?demo=1&state=long&view=reveal&stream=0");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    const topbar = document.querySelector(".topbar");
    expect(topbar).not.toBeNull();
    const title = within(topbar as HTMLElement).getByTitle(/Extended Director/);
    expect(title).toHaveTextContent(/Extended Director/);
  });

  it("saves a title from the reveal show", async () => {
    setUrl("?demo=1&view=reveal&stream=0");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    const field = screen.getByLabelText("Track title");
    fireEvent.change(field, { target: { value: "New Name" } });
    fireEvent.click(screen.getByRole("button", { name: "Save title" }));
    expect(await screen.findByText("Track title saved.")).toBeInTheDocument();
    expect(
      await screen.findByRole("heading", { level: 2, name: "New Name" }),
    ).toBeInTheDocument();
  });

  it("redacts a comment before the reveal", async () => {
    setUrl("?demo=1&state=reveal-ready&view=reveal&stream=0");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    fireEvent.click(screen.getByRole("button", { name: /S37GD2/ }));
    const text = "The bassline answer in the second half is the best thing I heard all week.";
    expect(await screen.findByText(text)).toBeInTheDocument();
    fireEvent.click(
      screen.getAllByRole("button", { name: /Redact .* comment/ })[0],
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Redact this comment?",
    });
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Redact comment" }),
    );
    expect(
      await screen.findByText("Comment redacted. It will not appear in the reveal."),
    ).toBeInTheDocument();
    expect(screen.queryByText(text)).not.toBeInTheDocument();
  });

  it("publishes the reveal from the presenter", async () => {
    setUrl("?demo=1&state=reveal-ready&view=reveal");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    fireEvent.click(screen.getByRole("button", { name: "Publish reveal" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Publish the reveal?",
    });
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Publish reveal" }),
    );
    expect(
      await screen.findByText("Reveal published to the reveal channel."),
    ).toBeInTheDocument();
    expect(screen.getByText("Published")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Publish reveal" }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByText(/public credits are hidden too/),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Show names|Hide names/ }));
    const off = await screen.findByRole("dialog", {
      name: "Show names on screen?",
    });
    expect(within(off).getByText(/published reveal/i)).toBeInTheDocument();
    fireEvent.click(
      within(off).getByRole("button", { name: "Show names" }),
    );
    expect(
      screen.getByText(/The reveal is public. This window shows the credits/),
    ).toBeInTheDocument();
  });

  it("disables publish and routes the host to the blocking assignment", async () => {
    setUrl("?demo=1&view=reveal&blocked=1&dialog=publish");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    expect(
      screen.getByRole("button", { name: "Publish blocked" }),
    ).toBeDisabled();
    const dialog = await screen.findByRole("dialog", {
      name: "Publish the reveal?",
    });
    expect(
      within(dialog).getByRole("button", { name: "Publish reveal" }),
    ).toBeDisabled();
    expect(
      within(dialog).getByText("The reveal is still blocked."),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("Track SUENNZ · R12")).toBeInTheDocument();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Go to mission control" }),
    );
    expect(
      await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" }),
    ).toBeInTheDocument();
  });

  it("changes one assignment before the schedule is locked", async () => {
    setUrl("?demo=1&view=plan&state=flexible");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    const firstCell = screen.getAllByRole("button", {
      name: /Edit R02 track/,
    })[0];
    firstCell.focus();
    fireEvent.keyDown(firstCell, { key: "ArrowRight" });
    expect(document.activeElement).toHaveAccessibleName(/Edit R03 track/);
    fireEvent.click(firstCell);
    const dialog = await screen.findByRole("dialog", {
      name: "Change R02 assignment",
    });
    const select = await within(dialog).findByLabelText("New holder");
    expect((select as HTMLSelectElement).value).toBe("");
    expect(
      within(dialog).getByRole("button", { name: "Save change" }),
    ).toBeDisabled();
    const options = within(select).getAllByRole("option");
    expect(options.length).toBeGreaterThan(1);
    fireEvent.change(select, { target: { value: options[1].getAttribute("value") } });
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Save change" }),
    );
    expect(
      await screen.findByText("Schedule saved as a new version."),
    ).toBeInTheDocument();
    expect(screen.getByText("Plan v2")).toBeInTheDocument();
    expect(
      screen.queryByRole("dialog", { name: "Change R02 assignment" }),
    ).not.toBeInTheDocument();
  });

  it("explains when no valid swap exists", async () => {
    setUrl("?demo=1&view=plan&state=dense&dialog=edit&nocandidates=1");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Change R02 assignment",
    });
    expect(
      await within(dialog).findByText(
        /No person in this round can take this track/,
      ),
    ).toBeInTheDocument();
    expect(
      await within(dialog).findByRole("button", { name: "Replace draft" }),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", { name: "Save change" }),
    ).toBeDisabled();
  });

  // scenario: The join phase starts with the copy action
  it("copies the join instructions during the join phase", async () => {
    setUrl("?demo=1&state=join-phase&view=mission");
    render(<App />);
    expect(
      await screen.findByRole("heading", { name: "Invite participants" }),
    ).toBeInTheDocument();
    expect(screen.getByText("/swap join")).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "Copy join instructions" }),
    );
    expect(
      await screen.findByText("Join instructions copied."),
    ).toBeInTheDocument();
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(
      expect.stringContaining(".mptm"),
    );
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(
      expect.stringContaining("20 MiB"),
    );
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(
      expect.stringContaining("3. Make one track from the starter pack"),
    );
  });

  it("shows the copy fallback when the clipboard fails", async () => {
    setUrl("?demo=1&state=join-phase&view=mission");
    const writeText = vi
      .mocked(navigator.clipboard.writeText)
      .mockRejectedValueOnce(new Error("blocked"));
    render(<App />);
    await screen.findByRole("heading", { name: "Invite participants" });
    fireEvent.click(
      screen.getByRole("button", { name: "Copy join instructions" }),
    );
    expect(
      await screen.findByText(
        "Could not copy. Select the text below and copy it.",
      ),
    ).toBeInTheDocument();
    expect(writeText).toHaveBeenCalled();
    expect(
      screen.getByText(/1\. Run \/swap join in the server\./),
    ).toBeInTheDocument();
  });

  it("renders every join step with its values and no placeholder", async () => {
    setUrl("?demo=1&state=join-phase&view=mission");
    render(<App />);
    const heading = await screen.findByRole("heading", {
      name: "Invite participants",
    });
    const card = heading.closest("section")!;
    expect(card.textContent).not.toMatch(/\{[a-z]+\}/);
    expect(card.textContent).toContain("Run /swap join in the server.");
    expect(card.textContent).toMatch(
      /The bot then asks in your DMs how many tracks you will edit/,
    );
    expect(card.querySelector(".join-steps strong")).toBeNull();
  });

  it("shows the join instructions in the setup review", async () => {
    setUrl("?demo=1&view=setup&step=review");
    render(<App />);
    expect(
      await screen.findByRole("heading", { name: "Invite participants" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Copy join instructions" }),
    ).toBeDisabled();
    expect(screen.getByText("Draft preview")).toBeInTheDocument();
  });

  it("shows the first-run state", async () => {
    setUrl("?demo=1&state=empty");
    render(<App />);
    expect(
      await screen.findByRole("heading", {
        level: 1,
        name: /set up monsquaz swap/i,
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Connect the bot" }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Connect the bot" }));
    expect(
      await screen.findByRole("heading", { name: "Connect the Discord bot" }),
    ).toBeInTheDocument();
  });

  // scenario: The host sees why Continue is not available without an event name
  it("does not show sample data as the event name on the first run", async () => {
    setUrl("?demo=1&state=empty&view=setup");
    render(<App />);
    const name = await screen.findByLabelText("Event name");
    expect(name).toHaveValue("");
    expect(name).not.toHaveAttribute("placeholder", "Night Shift Vol. 2");
    const next = screen.getByRole("button", { name: "Continue" });
    expect(next).toBeDisabled();
    expect(next).toHaveAccessibleDescription("Name the event to continue.");
    expect(screen.getByText("Name the event to continue.")).toBeVisible();
    fireEvent.change(name, { target: { value: "Winter Swap" } });
    expect(next).toBeEnabled();
    expect(screen.queryByText("Name the event to continue.")).not.toBeInTheDocument();
  });

  it("opens a prefilled issue from the help menu", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Open help" }));
    fireEvent.click(screen.getByRole("button", { name: "Report a problem" }));
    await waitFor(() =>
      expect(vi.mocked(openUrl)).toHaveBeenCalledWith(
        expect.stringMatching(
          /^https:\/\/github\.com\/RAMPKORV\/monsquaz-swap\/issues\/new\?/,
        ),
      ),
    );
  });

  it("filters the audit log", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Audit log" }));
    expect(
      await screen.findByRole("heading", {
        level: 1,
        name: "Audit log",
      }),
    ).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Search the audit log"), {
      target: { value: "SCZ7MH" },
    });
    expect(screen.getByText("2 of 20 entries")).toBeInTheDocument();
  });

  it("does not offer local data deletion until the command exists", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", {
      level: 1,
      name: "Settings",
    });
    expect(
      screen.queryByRole("button", { name: "Delete event data" }),
    ).not.toBeInTheDocument();
    expect(screen.queryByText("Danger zone")).not.toBeInTheDocument();
  });

  it("switches between dark and light themes", async () => {
    const { container } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const app = container.querySelector(".app");
    expect(app).toHaveAttribute("data-theme", "dark");
    fireEvent.click(
      screen.getByRole("button", { name: "Switch to light theme" }),
    );
    expect(app).toHaveAttribute("data-theme", "light");
    fireEvent.click(
      screen.getByRole("button", { name: "Switch to dark theme" }),
    );
    expect(app).toHaveAttribute("data-theme", "dark");
  });

  it("selects the theme from the settings radio group", async () => {
    const { container } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", {
      level: 1,
      name: "Settings",
    });
    fireEvent.click(screen.getByRole("radio", { name: /^Light/ }));
    expect(container.querySelector(".app")).toHaveAttribute(
      "data-theme",
      "light",
    );
  });

  it("moves focus to the page heading after navigation", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Audit log" }));
    const heading = await screen.findByRole("heading", {
      level: 1,
      name: "Audit log",
    });
    expect(heading).toHaveFocus();
    expect(document.title).toBe("Audit log, Monsquaz Swap");
  });

  it("saves settings and reports the result", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", {
      level: 1,
      name: "Settings",
    });
    const retention = screen.getByLabelText("Keep files for");
    fireEvent.change(retention, { target: { value: "30" } });
    fireEvent.click(
      screen.getAllByRole("button", { name: "Save changes" })[0],
    );
    expect(
      await screen.findByText("Settings saved on this computer."),
    ).toBeInTheDocument();
  });

  it("opens the command palette with Ctrl K and navigates", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(
      screen.getByRole("dialog", { name: "Command palette" }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("option", { name: /go to audit log/i }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "Audit log" }),
    ).toBeInTheDocument();
  });

  it("walks the event setup and creates a preview event", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Setup/ }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "Event setup" }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Create event" }));
    expect(
      await screen.findByText(/Preview: Night Shift Vol. 2 is ready/i),
    ).toBeInTheDocument();
  });

  it("shows the async expiry, re-offer, reminder, and zoned release settings", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Setup/ }));
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByRole("radio", { name: /Async/ }));
    expect(screen.getByLabelText("Expiry protection")).toHaveValue(
      "strike_cooldown",
    );
    expect(screen.getByLabelText("Re-offer after expiry")).toHaveValue("never");
    expect(screen.getByLabelText("Claim reminder")).toHaveValue("6");
    expect(
      screen.getByLabelText("Release time"),
    ).toHaveAttribute("type", "time");
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(await screen.findByText("Strike and cooldown")).toBeInTheDocument();
    expect(
      screen.getByText("6 hours after the offer"),
    ).toBeInTheDocument();
    expect(screen.getByText(/two waves/)).toBeInTheDocument();
  });

  it("refuses a claim reminder at the end of the claim window", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Setup/ }));
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByRole("radio", { name: /Async/ }));
    fireEvent.change(screen.getByLabelText("Claim window"), {
      target: { value: "6" },
    });
    fireEvent.change(screen.getByLabelText("Claim reminder"), {
      target: { value: "6" },
    });
    expect(
      screen.getByText(/claim reminder must be before the end of the 6-hour/i),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Continue" })).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Claim window"), {
      target: { value: "12" },
    });
    expect(
      screen.queryByText(/claim reminder must be before/i),
    ).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Continue" })).toBeEnabled();
  });

  // scenario: A classic event ignores the async claim reminder
  it("creates a classic event after an invalid async reminder", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Setup/ }));
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByRole("radio", { name: /Async/ }));
    fireEvent.change(screen.getByLabelText("Claim window"), {
      target: { value: "6" },
    });
    fireEvent.change(screen.getByLabelText("Claim reminder"), {
      target: { value: "6" },
    });
    expect(screen.getByRole("button", { name: "Continue" })).toBeDisabled();
    fireEvent.click(screen.getByRole("radio", { name: /Classic/ }));
    expect(screen.getByRole("button", { name: "Continue" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(screen.getByRole("button", { name: "Create event" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "Create event" }));
    expect(
      await screen.findByText(/Preview: Night Shift Vol. 2 is ready/i),
    ).toBeInTheDocument();
  });

  it("shows the fill-in flow and both fill-in windows", async () => {
    setUrl("?demo=1&view=setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.getAllByLabelText("Fill-in flow")).toHaveLength(1);
    expect(screen.getByLabelText("Fill-in flow")).toHaveValue("host_appoints");
    expect(screen.getByLabelText("Fill-in claim window")).toHaveValue(6);
    expect(screen.getByLabelText("Fill-in edit window")).toHaveValue(24);
  });

  it("uses roster lookup groups and disables the manual fields", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Setup/ }));
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.change(screen.getByLabelText("Group suggestion"), {
      target: { value: "Lookup" },
    });
    expect(screen.getByLabelText("People per group")).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(await screen.findByText("From the locked roster")).toBeInTheDocument();
  });

  it("filters the participant roster", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Participants/ }));
    expect(
      await screen.findByRole("heading", { level: 1, name: /Participants/ }),
    ).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Search participants"), {
      target: { value: "Noor" },
    });
    expect(screen.getByText("1 of 14")).toBeInTheDocument();
  });

  it("pauses a participant from the roster", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Participants/ }));
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Pause" }));
    expect(
      await screen.findByText(/the participant is paused/i),
    ).toBeInTheDocument();
  });

  it("clears the expiry strikes when the host resumes a participant", async () => {
    setUrl("?demo=1&state=expiry");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Async Autumn Queue" });
    fireEvent.click(screen.getByRole("button", { name: /Participants/ }));
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    expect(screen.getByText("2 expired offers")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Resume" }));
    expect(screen.queryByText("2 expired offers")).not.toBeInTheDocument();
    expect(
      await screen.findByText(/expiry strikes and the cooldown are cleared/i),
    ).toBeInTheDocument();
  });

  it("marks a participant as left only after two confirmations", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Participants/ }));
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Mark as left" }));
    expect(
      screen.getByText(/held track is skipped now and returns unchanged/i),
    ).toBeInTheDocument();
    expect(screen.getByText(/only you can undo this/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Mark as left now" }));
    expect(
      await screen.findByText(/the participant left the event/i),
    ).toBeInTheDocument();
  });

  it("cancels a leave without a change", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Participants/ }));
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Mark as left" }));
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(
      screen.queryByText(/held track is skipped now/i),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByText(/the participant left the event/i),
    ).not.toBeInTheDocument();
  });

  it("asks a left participant back only after two confirmations", async () => {
    setUrl("?demo=1&state=leave");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Participants/ }));
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Restore" }));
    expect(screen.getByText(/the bot sends one DM/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Send the restore DM" }));
    expect(
      await screen.findByText(/the bot asks the participant/i),
    ).toBeInTheDocument();
  });

  it("hides host-only planner data in participant view", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Schedule/ }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "Schedule planner" }),
    ).toBeInTheDocument();
    expect(screen.queryByText("Fun estimate")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Group A" }));
    expect(
      document.querySelectorAll(".matrix__row--match").length,
    ).toBeGreaterThan(0);
    fireEvent.click(
      screen.getByRole("button", { name: "Preview participant redaction" }),
    );
    expect(
      screen.getByText(/only this sample participant's assignments are visible/i),
    ).toBeInTheDocument();
    expect(screen.queryByText("Groups")).not.toBeInTheDocument();
    expect(document.querySelectorAll(".matrix__row--match").length).toBe(0);
    expect(
      screen.queryByRole("button", { name: "Group A" }),
    ).not.toBeInTheDocument();
  });

  it("filters the planner by group and shows the rotation phases", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Schedule/ }));
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    expect(screen.getByText(/Phase 1 · R/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Group A" }));
    expect(screen.getByRole("button", { name: "Group A" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    expect(
      screen.getByText(/Highlighting Group A · \d+ tracks/),
    ).toBeInTheDocument();
    expect(document.querySelectorAll(".matrix__row--match").length).toBeGreaterThan(
      0,
    );
    fireEvent.click(screen.getByRole("button", { name: "All groups" }));
    expect(document.querySelectorAll(".matrix__row--match").length).toBe(0);
  });

  it("confirms before locking the schedule", async () => {
    setUrl("?demo=1&state=not-started");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Schedule/ }));
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    fireEvent.click(screen.getByRole("button", { name: "Lock schedule" }));
    expect(
      screen.getByRole("dialog", { name: "Lock this schedule?" }),
    ).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(
      screen.queryByRole("dialog", { name: "Command palette" }),
    ).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(
      screen.queryByRole("dialog", { name: "Lock this schedule?" }),
    ).not.toBeInTheDocument();
  });

  it("generates a preview schedule from the planner", async () => {
    setUrl("?demo=1&state=not-started");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Schedule/ }));
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    fireEvent.click(screen.getByRole("button", { name: "Replace draft…" }));
    fireEvent.click(screen.getByRole("button", { name: "Replace draft" }));
    expect(
      await screen.findByText(/a draft schedule is generated/i),
    ).toBeInTheDocument();
  });

  it("validates a bot token and maps channels", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Reconnect bot" }));
    expect(
      screen.getByRole("dialog", { name: "Connect the Discord bot" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Save connection" }),
    ).not.toBeInTheDocument();

    const token = screen.getByLabelText("Bot token");
    expect(token).toHaveAttribute("type", "password");
    fireEvent.change(token, {
      target: {
        value:
          "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Validate token" }));
    expect(
      await screen.findByText(/token accepted/i),
    ).toBeInTheDocument();
    expect(screen.getByLabelText("Server")).toBeInTheDocument();
    expect(screen.getByLabelText("Announcement channel")).toHaveValue(
      "1184276040001",
    );
    expect(screen.getByLabelText("Reveal channel")).toHaveValue(
      "1184276040002",
    );
  });

  it("maps an optional host channel for the bot lock message", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expect(screen.getAllByText("Host channel").length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole("button", { name: "Reconnect bot" }));
    const dialog = screen.getByRole("dialog", { name: "Connect the Discord bot" });
    fireEvent.change(screen.getByLabelText("Bot token"), {
      target: {
        value:
          "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Validate token" }));
    await screen.findByText(/token accepted/i);
    const host = within(dialog).getByLabelText("Host channel");
    // DEFAULT: empty means the announcement channel.
    expect(host).toHaveValue("");
    expect(host).toHaveAccessibleDescription(
      "Private channel for host alerts. Optional; the bot lock message goes here.",
    );
    fireEvent.change(host, { target: { value: "1184276040004" } });
    fireEvent.click(screen.getByRole("button", { name: "Save connection" }));
    await screen.findByText(/connection saved\. send a test direct message/i);
    expect(within(dialog).getByText("#swap-help")).toBeInTheDocument();
  });

  it("rejects a malformed token before any Discord request", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Reconnect bot" }));
    fireEvent.change(screen.getByLabelText("Bot token"), {
      target: { value: "short" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Validate token" }));
    expect(
      await screen.findByText(/discord rejected this token/i),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Save connection" }),
    ).toBeDisabled();
  });

  it("invalidates the validated identity when the token changes", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Reconnect bot" }));
    const dialog = screen.getByRole("dialog", { name: "Connect the Discord bot" });
    const token = screen.getByLabelText("Bot token");
    fireEvent.change(token, {
      target: {
        value:
          "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Validate token" }));
    await screen.findByText(/token accepted/i, {}, { timeout: 3_000 });
    fireEvent.change(token, {
      target: {
        value:
          "dddddddddddddddddddddddd.eeeeee.fffffffffffffffffffffffffff",
      },
    });
    expect(
      within(dialog).queryByText(/Monsquaz Bot \(1184\)/),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Save connection" }),
    ).toBeDisabled();
  });

  it("saves the bot connection and clears the token from the form", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Reconnect bot" }));
    const token = screen.getByLabelText("Bot token");
    fireEvent.change(token, {
      target: {
        value:
          "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Validate token" }));
    await screen.findByText(/token accepted/i);
    fireEvent.click(screen.getByRole("button", { name: "Save connection" }));
    expect(
      await screen.findByText(/connection saved\. send a test direct message/i),
    ).toBeInTheDocument();
    expect(screen.getByLabelText("Bot token")).toHaveValue("");
    expect(
      screen.queryByDisplayValue(
        "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      ),
    ).not.toBeInTheDocument();
  });

  it("sends a test direct message after saving", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Reconnect bot" }));
    fireEvent.change(screen.getByLabelText("Bot token"), {
      target: {
        value:
          "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Validate token" }));
    await screen.findByText(/token accepted/i);
    fireEvent.click(screen.getByRole("button", { name: "Save connection" }));
    await screen.findByText(/connection saved\. send a test direct message/i);
    fireEvent.change(screen.getByLabelText("Send a test direct message"), {
      target: { value: "11840000000000000" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Send test" }));
    expect(
      await screen.findByText(/test preview: this build does not send a message/i),
    ).toBeInTheDocument();
  });

  it("offers a session-only fallback when the keychain is unavailable", async () => {
    setUrl("?demo=1&view=settings&dialog=bot&botKeychain=down");
    render(<App />);
    expect(
      await screen.findByRole("dialog", { name: "Connect the Discord bot" }),
    ).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Bot token"), {
      target: {
        value:
          "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Validate token" }));
    await screen.findByText(/token accepted/i);
    fireEvent.click(screen.getByRole("button", { name: "Save connection" }));
    expect(
      await screen.findByText(/does not provide a keychain/i),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Save connection" }),
    ).toBeDisabled();
    fireEvent.click(
      screen.getByRole("checkbox", { name: /use this session only/i }),
    );
    expect(
      screen.getByRole("button", { name: "Save for this session" }),
    ).toBeEnabled();
    fireEvent.click(
      screen.getByRole("button", { name: "Save for this session" }),
    );
    expect(
      await screen.findByText(/connection saved for this session only/i),
    ).toBeInTheDocument();
  });

  it("removes the stored connection after confirmation", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expect(screen.getByText("Connected")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Reconnect bot" }));
    fireEvent.click(screen.getByRole("button", { name: "Remove connection" }));
    fireEvent.click(
      screen.getByRole("button", { name: "Confirm remove connection" }),
    );
    expect(
      await screen.findByText(/connection removed/i),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(
      await screen.findByRole("button", { name: "Add bot token" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Not configured")).toBeInTheDocument();
  });

  it("offers a notification test in settings", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", {
      level: 1,
      name: "Settings",
    });
    fireEvent.click(
      screen.getByRole("button", { name: "Send test notification" }),
    );
    expect(
      await screen.findByText(
        "Preview: native notifications are not sent in this build.",
      ),
    ).toBeInTheDocument();
  });

  it("shows a recoverable error state", async () => {
    setUrl("?demo=1&state=error");
    render(<App />);
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("MSW-UI-001");
    expect(
      screen.getByRole("button", { name: "Retry" }),
    ).toBeInTheDocument();
  });
});

describe("toast lifecycle", () => {
  const notificationTest = vi.mocked(sendTestNotification);
  const realNotificationTest = notificationTest.getMockImplementation();

  async function advance(milliseconds: number) {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(milliseconds);
    });
  }

  // Open Settings with real timers, then take over time before the toast
  // starts, so the dwell window is exact.
  async function showNotificationToast() {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    vi.useFakeTimers();
    fireEvent.click(
      screen.getByRole("button", { name: "Send test notification" }),
    );
    await advance(250);
  }

  afterEach(() => {
    vi.useRealTimers();
    notificationTest.mockReset();
    if (realNotificationTest) {
      notificationTest.mockImplementation(realNotificationTest);
    }
  });

  it("expires a success toast after five seconds", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce(
      "Test notification sent.",
    );
    await showNotificationToast();
    expect(screen.getByText("Test notification sent.")).toBeInTheDocument();
    await advance(4999);
    expect(screen.getByText("Test notification sent.")).toBeInTheDocument();
    await advance(2);
    expect(
      screen.queryByText("Test notification sent."),
    ).not.toBeInTheDocument();
  });

  it("expires an info toast after five seconds", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce(
      "Preview: native notifications are not sent in this build.",
    );
    await showNotificationToast();
    expect(
      screen.getByText(
        "Preview: native notifications are not sent in this build.",
      ),
    ).toBeInTheDocument();
    await advance(5002);
    expect(
      screen.queryByText(
        "Preview: native notifications are not sent in this build.",
      ),
    ).not.toBeInTheDocument();
  });

  it("reads the tone from the message", () => {
    expect(toastTone("Could not save the title.")).toBe("error");
    expect(toastTone("Resolve the claim cap in mission control.")).toBe(
      "warning",
    );
    expect(toastTone("Preview: the schedule is locked.")).toBe("info");
    expect(toastTone("Schedule saved as a new version.")).toBe("success");
  });

  it("pauses a success toast on hover and resumes on leave", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce(
      "Test notification sent.",
    );
    await showNotificationToast();
    const toast = screen.getByText("Test notification sent.").closest(".toast");
    expect(toast).not.toBeNull();
    fireEvent.pointerOver(toast as Element);
    await advance(6000);
    expect(screen.getByText("Test notification sent.")).toBeInTheDocument();
    fireEvent.pointerOut(toast as Element);
    await advance(4999);
    expect(screen.getByText("Test notification sent.")).toBeInTheDocument();
    await advance(2);
    expect(
      screen.queryByText("Test notification sent."),
    ).not.toBeInTheDocument();
  });

  it("pauses a success toast while focus is inside it", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce(
      "Test notification sent.",
    );
    await showNotificationToast();
    act(() => {
      screen.getByRole("button", { name: "Dismiss message" }).focus();
    });
    await advance(6000);
    expect(screen.getByText("Test notification sent.")).toBeInTheDocument();
    act(() => {
      screen.getByRole("heading", { level: 1, name: "Settings" }).focus();
    });
    await advance(4999);
    expect(screen.getByText("Test notification sent.")).toBeInTheDocument();
    await advance(2);
    expect(
      screen.queryByText("Test notification sent."),
    ).not.toBeInTheDocument();
  });

  it("keeps an error toast after ten seconds", async () => {
    vi.mocked(sendTestNotification).mockRejectedValueOnce(new Error("offline"));
    await showNotificationToast();
    expect(
      screen.getByText("Could not send the test notification."),
    ).toBeInTheDocument();
    await advance(10_000);
    expect(
      screen.getByText("Could not send the test notification."),
    ).toBeInTheDocument();
  });

  it("clears a success toast on navigation", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce(
      "Test notification sent.",
    );
    await showNotificationToast();
    fireEvent.click(screen.getByRole("button", { name: "Mission control" }));
    await advance(0);
    expect(
      screen.queryByText("Test notification sent."),
    ).not.toBeInTheDocument();
  });

  it("keeps an error toast on navigation", async () => {
    vi.mocked(sendTestNotification).mockRejectedValueOnce(new Error("offline"));
    await showNotificationToast();
    fireEvent.click(screen.getByRole("button", { name: "Mission control" }));
    await advance(0);
    expect(
      screen.getByText("Could not send the test notification."),
    ).toBeInTheDocument();
  });

  it("clears a success toast when a dialog opens", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce(
      "Test notification sent.",
    );
    await showNotificationToast();
    fireEvent.click(screen.getByRole("button", { name: "Reconnect bot" }));
    await advance(0);
    expect(
      screen.queryByText("Test notification sent."),
    ).not.toBeInTheDocument();
  });

  it("does not move focus when a toast expires", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce(
      "Test notification sent.",
    );
    await showNotificationToast();
    const settingsButton = screen.getByRole("button", { name: "Settings" });
    act(() => {
      settingsButton.focus();
    });
    await advance(5002);
    expect(
      screen.queryByText("Test notification sent."),
    ).not.toBeInTheDocument();
    expect(document.activeElement).toBe(settingsButton);
  });
});

describe("classic seed round", () => {
  it("opens Round 1 after the host uploads a pack", async () => {
    setUrl("?demo=1&state=seed-setup&view=mission");
    render(<App />);
    expect(
      await screen.findByRole("heading", { name: "Round 1 · Seed round" }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Upload the starter pack…" }));
    expect(
      await screen.findByText("demo-pack.zip · 11.8 MiB"),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Open Round 1" }));
    expect(
      await screen.findByText("Round 1 is open. The pack is queued for delivery."),
    ).toBeInTheDocument();
  });

  it("shows a message when the file picker fails in the desktop app", async () => {
    const dialog = await import("@tauri-apps/plugin-dialog");
    vi.mocked(dialog.open).mockRejectedValueOnce(
      new Error("dialog.open not allowed"),
    );
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {},
      configurable: true,
    });
    try {
      setUrl("?demo=1&state=seed-setup&view=mission");
      render(<App />);
      fireEvent.click(
        await screen.findByRole("button", { name: "Upload the starter pack…" }),
      );
      expect(
        await screen.findByText(/dialog\.open not allowed/),
      ).toBeInTheDocument();
    } finally {
      delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    }
  });

  it("opens Round 1 without an upload when the event has no pack", async () => {
    setUrl("?demo=1&state=seed-setup&view=mission&packType=None");
    render(<App />);
    expect(
      await screen.findByRole("heading", { name: "Round 1 · Seed round" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /Upload the starter pack/ }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByText(/Each seeded participant makes one track\. Round 1/),
    ).toBeInTheDocument();
    const open = screen.getByRole("button", { name: "Open Round 1" });
    expect(open).toBeEnabled();
    fireEvent.click(open);
    expect(await screen.findByText("Round 1 is open.")).toBeInTheDocument();
  });

  it("asks for the style of a reference track, not its audio", async () => {
    setUrl("?demo=1&state=seed-setup&view=mission&packType=Reference%20track");
    render(<App />);
    expect(
      await screen.findByRole("button", { name: "Upload the reference track…" }),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/in the style of the reference track/),
    ).toBeInTheDocument();
    expect(screen.getByText(/must not use its audio/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open Round 1" })).toBeDisabled();
  });

  it("confirms before the seed round closes and the roster locks", async () => {
    setUrl("?demo=1&state=join-phase&view=mission");
    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Close seed round and lock roster",
      }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Close the seed round?",
    });
    expect(
      within(dialog).getByText(/Seed intake stops and the roster locks/),
    ).toBeInTheDocument();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Close and lock roster" }),
    );
    expect(
      await screen.findByText(/Seed round closed\./),
    ).toBeInTheDocument();
  });
});

describe("flexible participation", () => {
  it("shows the coverage gaps from a flexible plan", async () => {
    setUrl("?demo=1&state=flexible&view=plan");
    render(<App />);
    expect(
      await screen.findByText("15 assignments are empty."),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/A lower handoff cap or a stranded turn/),
    ).toBeInTheDocument();
    expect(screen.getByText(/Fill the gaps with a/)).toBeInTheDocument();
  });
});

describe("async queue", () => {
  it("shows the queue coverage and dispatches a wave", async () => {
    setUrl("?demo=1&state=async&view=mission");
    render(<App />);
    expect(
      await screen.findByRole("heading", { name: "Async queue" }),
    ).toBeInTheDocument();
    expect(screen.getByText(/8 of 40/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Send offers now" }));
    expect(
      await screen.findByText("Wave dispatched. 4 offers queued."),
    ).toBeInTheDocument();
  });
});


  it("sets the fill-in flow and both fill-in windows", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Setup/ }));
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const flow = screen.getByLabelText("Fill-in flow");
    expect(flow).toHaveValue("host_appoints");
    fireEvent.change(flow, { target: { value: "auto_chain" } });
    fireEvent.change(screen.getByLabelText("Fill-in edit window"), {
      target: { value: "48" },
    });
    fireEvent.change(screen.getByLabelText("Fill-in claim window"), {
      target: { value: "12" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(
      await screen.findByText(/Automatic chain · 12 h to claim, 48 h to edit/),
    ).toBeInTheDocument();
  });

  it("appoints the top eligible person in one click", async () => {
    setUrl("?demo=1&dialog=fillin&fillinFlow=host_appoints");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Assign a fill-in",
    });
    fireEvent.click(
      await within(dialog).findByRole("button", { name: "Offer to Tove" }),
    );
    expect(
      await screen.findByText("Fill-in assigned. The offer is queued."),
    ).toBeInTheDocument();
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Assign a fill-in" }),
      ).not.toBeInTheDocument(),
    );
  });

  it("keeps the dialog open with the error when the offer fails", async () => {
    setUrl("?demo=1&dialog=fillin&fillinFlow=host_appoints&fillinFail=1");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Assign a fill-in",
    });
    fireEvent.click(
      await within(dialog).findByRole("button", { name: "Offer to Tove" }),
    );
    expect(
      await within(dialog).findByText(/The offer could not be sent/),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("dialog", { name: "Assign a fill-in" }),
    ).toBeInTheDocument();
  });

  it("builds an ordered list only for the host list flow", async () => {
    setUrl("?demo=1&dialog=fillin&fillinFlow=host_list");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Assign a fill-in",
    });
    expect(await within(dialog).findByText(/1. Tove/)).toBeInTheDocument();
    expect(within(dialog).getByText(/2. Jules/)).toBeInTheDocument();
    expect(
      within(dialog).queryByRole("button", { name: "Offer in list order" }),
    ).not.toBeInTheDocument();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Move Tove down" }),
    );
    expect(within(dialog).getByText(/1. Jules/)).toBeInTheDocument();
    fireEvent.click(
      within(dialog).getByRole("button", {
        name: "Remove Jules from the list",
      }),
    );
    expect(
      within(dialog.querySelector(".ordered-picker")!).queryByText(/Jules/),
    ).not.toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", { name: "Start list (1)" }),
    ).toBeEnabled();
  });

  // scenario: The fill-in review explains a track that no one can take
  it("explains an empty candidate list and offers the real escapes", async () => {
    setUrl("?demo=1&dialog=fillin&fillinFlow=host_appoints&fillinEmpty=1");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Assign a fill-in",
    });
    expect(
      await within(dialog).findByText("No one can take this track now."),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText(/Already holds a track this round/),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", { name: "Pass unchanged" }),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText(
        "Pass now. The track goes on unchanged when the next round opens.",
      ),
    ).toBeInTheDocument();
    expect(
      within(dialog).queryByRole("button", { name: "Change fill-in flow" }),
    ).not.toBeInTheDocument();
  });

  it("passes a stranded track unchanged", async () => {
    setUrl("?demo=1&dialog=fillin&fillinFlow=host_appoints&fillinEmpty=1");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Assign a fill-in",
    });
    fireEvent.click(
      await within(dialog).findByRole("button", { name: "Pass unchanged" }),
    );
    expect(
      await screen.findByText(
        "Track passed unchanged. The next round opens normally.",
      ),
    ).toBeInTheDocument();
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Assign a fill-in" }),
      ).not.toBeInTheDocument(),
    );
  });

  it("opens the same launcher from a stranded holder cell", async () => {
    setUrl("?demo=1&state=stranded&view=plan");
    render(<App />);
    const cells = await screen.findAllByRole("button", {
      name: /fill-in for R03 track/i,
    });
    expect(cells).toHaveLength(2);
    fireEvent.click(cells[0]!);
    const dialog = await screen.findByRole("dialog", {
      name: "Assign a fill-in",
    });
    expect(within(dialog).getByText(/skipped after claim/)).toBeInTheDocument();
    expect(
      within(dialog).getByText("Round deadline"),
    ).toBeInTheDocument();
    expect(within(dialog).queryByLabelText("Track code")).not.toBeInTheDocument();
  });

  it("opens the launcher from an active gap cell", async () => {
    setUrl("?demo=1&state=stranded&view=plan");
    render(<App />);
    const cells = await screen.findAllByRole("button", {
      name: /fill-in for R03 track/i,
    });
    fireEvent.click(cells[1]!);
    const dialog = await screen.findByRole("dialog", {
      name: "Assign a fill-in",
    });
    expect(within(dialog).getByText(/Gap · no holder/)).toBeInTheDocument();
    expect(
      within(dialog).queryByLabelText("Track code"),
    ).not.toBeInTheDocument();
  });

  it("keeps the plan edit and hides the fill-in on a draft cell", async () => {
    setUrl("?demo=1&state=flexible&view=plan");
    render(<App />);
    expect(
      await screen.findByRole("heading", { level: 1, name: "Schedule planner" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /Assign a fill-in/ }),
    ).not.toBeInTheDocument();
    expect(
      screen.getAllByRole("button", { name: /Edit R\d+ track/ }).length,
    ).toBeGreaterThan(0);
  });


  it("shows the fill-in branch of the leave dialog", async () => {
    setUrl("?demo=1&view=people&dialog=leave&person=fillin");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: /Mark Remy as left/,
    });
    expect(
      within(dialog).getByText(
        "This person has no personal seed track.",
      ),
    ).toBeInTheDocument();
    expect(
      within(dialog).queryByText(/seed track stays in the event/),
    ).not.toBeInTheDocument();
  });

  it("routes an expiry decision to the four host actions", async () => {
    setUrl("?demo=1&state=expiry&view=mission");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Async Autumn Queue" });
    expect(
      screen.getByText("Expiry", { selector: ".queue__meta span" }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Review expiry" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Expiry decision",
    });
    expect(
      within(dialog).getByRole("button", { name: "Pause participant" }),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", { name: "24-hour cooldown" }),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", { name: "Re-offer the track" }),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", { name: "Ignore the expiry" }),
    ).toBeInTheDocument();
  });

  it("keeps the participant menu in the viewport and returns focus on escape", async () => {
    setUrl("?demo=1&state=dense&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    const triggers = screen.getAllByRole("button", { name: /Actions for/ });
    const last = triggers[triggers.length - 1]!;
    fireEvent.click(last);
    expect(screen.getByRole("menu")).toBeInTheDocument();
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).not.toBeInTheDocument());
    expect(last).toHaveFocus();
  });

  it("puts focus inside the fill-in dialog", async () => {
    setUrl("?demo=1&dialog=fillin&fillinFlow=host_appoints");
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: "Assign a fill-in" });
    expect(dialog.contains(document.activeElement)).toBe(true);
  });

  it("keeps boundary host-list controls focusable and announces the move", async () => {
    setUrl("?demo=1&dialog=fillin&fillinFlow=host_list");
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: "Assign a fill-in" });
    const up = await within(dialog).findByRole("button", {
      name: "Move Tove up",
    });
    expect(up).toHaveAttribute("aria-disabled", "true");
    up.focus();
    fireEvent.click(up);
    expect(up).toHaveFocus();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Move Tove down" }),
    );
    expect(
      within(dialog).getByText("Tove moved to position 2 of 2."),
    ).toBeInTheDocument();
  });

  it("marks the selected fill-in candidate with a check and text", async () => {
    setUrl("?demo=1&dialog=fillin&fillinFlow=auto_chain");
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: "Assign a fill-in" });
    fireEvent.click(
      await within(dialog).findByText("Choose another person"),
    );
    fireEvent.click(
      await within(dialog).findByRole("button", { name: /Jules/ }),
    );
    expect(within(dialog).getAllByText("Selected").length).toBeGreaterThan(0);
  });

  it("names a gap cell in the accessible name", async () => {
    setUrl("?demo=1&state=stranded&view=plan");
    render(<App />);
    expect(
      await screen.findByRole("button", {
        name: /Gap: assign a fill-in for R03 track/,
      }),
    ).toBeInTheDocument();
  });

  it("opens a manual edit from a draft gap cell", async () => {
    setUrl("?demo=1&state=flexible&view=plan");
    render(<App />);
    const gaps = await screen.findAllByLabelText(/gap with no holder/);
    fireEvent.click(gaps[0]!);
    expect(
      await screen.findByRole("dialog", { name: /Change R\d+ assignment/ }),
    ).toBeInTheDocument();
  });


describe("lifecycleState", () => {
  it("maps setup, review, running, and reveal", async () => {
    const setup = await demoMissionControl("empty");
    expect(setup.event).toBeNull();
    expect(lifecycleState(setup)).toEqual(["current", "next", "next", "next"]);
    const review = await demoMissionControl("flexible");
    expect(lifecycleState(review)).toEqual(["done", "done", "current", "next"]);
    const running = await demoMissionControl("default");
    expect(lifecycleState(running)).toEqual(["done", "done", "done", "next"]);
    const reveal = await demoMissionControl("reveal-ready");
    expect(lifecycleState(reveal)[3]).not.toBe("next");
  });
});
