import { beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import App from "./App";
import {
  loadRevealPackage,
  resetDemoPlan,
  resetDemoReveal,
} from "./data/client";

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
    expect(packageData.album).toHaveLength(6);
  });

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
        level: 2,
        name: "Three decisions need a host call",
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /review decisions/i }),
    ).toBeInTheDocument();
  });

  it("opens the next round from mission control", async () => {
    setUrl("?demo=1&state=round-ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Open Round 4" }));
    expect(await screen.findByText(/Round 4 opened/i)).toBeInTheDocument();
  });

  it("locks the roster from mission control", async () => {
    setUrl("?demo=1&state=lock-ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Lock roster" }));
    const dialog = await screen.findByRole("dialog", { name: "Lock the roster?" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Lock roster" }));
    expect(await screen.findByText(/Roster locked\. 12 active/i)).toBeInTheDocument();
  });

  it("reveals the event from mission control", async () => {
    setUrl("?demo=1&state=reveal-ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Reveal event" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Reveal the event?",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Reveal event" }));
    expect(
      await screen.findByText(/2 track credits are queued/i),
    ).toBeInTheDocument();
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
    setUrl("?demo=1&state=extension-ready&dialog=decision");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Noor asked for 6 more hours",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Approve" }));
    expect(
      await screen.findByText(/host action “approve”/i),
    ).toBeInTheDocument();
  });

  it("confirms a missed turn before it changes seen state", async () => {
    setUrl("?demo=1&state=default&dialog=decision");
    render(<App />);
    const review = await screen.findByRole("dialog", {
      name: "Track S7F3A is overdue",
    });
    fireEvent.click(
      within(review).getByRole("button", { name: "Mark turn missed" }),
    );
    const confirm = await screen.findByRole("dialog", {
      name: "Mark the turn missed?",
    });
    expect(document.activeElement).toHaveTextContent("Cancel");
    fireEvent.click(
      within(confirm).getByRole("button", { name: "Mark turn missed" }),
    );
    expect(
      await screen.findByText(/host action “missed”/i),
    ).toBeInTheDocument();
  });

  it("starts stream-safe and confirms before showing names", async () => {
    setUrl("?demo=1&view=reveal");
    render(<App />);
    await screen.findByRole("button", { name: /Stream-safe/ });
    const toggle = screen.getByRole("button", { name: /Stream-safe/ });
    expect(toggle).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText(/seeded by Seed owner/)).toBeInTheDocument();
    expect(screen.queryByText("Host tools")).not.toBeInTheDocument();
    expect(screen.queryByText("Noor")).not.toBeInTheDocument();
    expect(screen.queryByText("Remy")).not.toBeInTheDocument();
    expect(
      screen.getByText("The bassline answer in the second half is the best thing I heard all week."),
    ).toBeInTheDocument();
    fireEvent.click(toggle);
    const dialog = await screen.findByRole("dialog", {
      name: "Turn off stream-safe mode?",
    });
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Turn off stream-safe" }),
    );
    expect(screen.getByText(/seeded by Noor/)).toBeInTheDocument();
    expect(screen.getByText("Host tools")).toBeInTheDocument();
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(toggle);
    expect(screen.getByText(/seeded by Seed owner/)).toBeInTheDocument();
    expect(toggle).toHaveAttribute("aria-pressed", "true");
  });

  it("keeps the full event name in the topbar title", async () => {
    setUrl("?demo=1&state=long&view=reveal&stream=0");
    render(<App />);
    await screen.findByRole("button", { name: /Stream-safe/ });
    const topbar = document.querySelector(".topbar");
    expect(topbar).not.toBeNull();
    const title = within(topbar as HTMLElement).getByTitle(/Extremely Long/);
    expect(title).toHaveTextContent(/Extremely Long/);
  });

  it("saves a title from the reveal show", async () => {
    setUrl("?demo=1&view=reveal&stream=0");
    render(<App />);
    await screen.findByRole("button", { name: /Stream-safe/ });
    const field = screen.getByLabelText("Track title");
    fireEvent.change(field, { target: { value: "New Name" } });
    fireEvent.click(screen.getByRole("button", { name: "Save title" }));
    expect(await screen.findByText("Track title saved.")).toBeInTheDocument();
    expect(
      await screen.findByRole("heading", { level: 2, name: "New Name" }),
    ).toBeInTheDocument();
  });

  it("redacts a comment before the reveal", async () => {
    setUrl("?demo=1&view=reveal&stream=0");
    render(<App />);
    await screen.findByRole("button", { name: /Stream-safe/ });
    const text = "The bassline answer in the second half is the best thing I heard all week.";
    expect(screen.getByText(text)).toBeInTheDocument();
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
    setUrl("?demo=1&view=reveal");
    render(<App />);
    await screen.findByRole("button", { name: /Stream-safe/ });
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
      screen.getByText(/Stream-safe hides the public credits/),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Stream-safe/ }));
    const off = await screen.findByRole("dialog", {
      name: "Turn off stream-safe mode?",
    });
    expect(within(off).getByText(/published reveal/i)).toBeInTheDocument();
    fireEvent.click(
      within(off).getByRole("button", { name: "Turn off stream-safe" }),
    );
    expect(
      screen.getByText("The reveal is public. Share the names."),
    ).toBeInTheDocument();
  });

  it("keeps the publish dialog open when the reveal is blocked", async () => {
    setUrl("?demo=1&view=reveal&blocked=1");
    render(<App />);
    await screen.findByRole("button", { name: /Stream-safe/ });
    fireEvent.click(screen.getByRole("button", { name: "Publish reveal" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Publish the reveal?",
    });
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Publish reveal" }),
    );
    expect(
      await within(dialog).findByText("The reveal is still blocked."),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("Track S7F3A · round 3")).toBeInTheDocument();
    expect(
      screen.queryByText("Reveal published to the reveal channel."),
    ).not.toBeInTheDocument();
  });

  it("changes one assignment before the schedule is locked", async () => {
    setUrl("?demo=1&view=plan&state=dense");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    const firstCell = screen.getAllByRole("button", {
      name: /Edit Round 2 track/,
    })[0];
    firstCell.focus();
    fireEvent.keyDown(firstCell, { key: "ArrowRight" });
    expect(document.activeElement).toHaveAccessibleName(/Edit Round 3 track/);
    fireEvent.click(firstCell);
    const dialog = await screen.findByRole("dialog", {
      name: "Change Round 2 assignment",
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
      screen.queryByRole("dialog", { name: "Change Round 2 assignment" }),
    ).not.toBeInTheDocument();
  });

  it("explains when no valid swap exists", async () => {
    setUrl("?demo=1&view=plan&state=dense&dialog=edit&nocandidates=1");
    render(<App />);
    await screen.findByRole("heading", {
      level: 1,
      name: "Schedule planner",
    });
    await screen.findByRole("dialog", {
      name: "Change Round 2 assignment",
    });
    expect(
      await screen.findByText(/No person in this round can take this track/),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole("button", { name: "Replace draft" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Save change" }),
    ).toBeDisabled();
  });

  it("copies the join instructions during the join phase", async () => {
    setUrl("?demo=1&state=join-phase&view=mission");
    render(<App />);
    expect(
      await screen.findByRole("heading", { name: "Invite participants" }),
    ).toBeInTheDocument();
    expect(screen.getByText("/swap join")).toBeInTheDocument();
    expect(screen.getByText("6 anonymous tracks")).toBeInTheDocument();
    expect(screen.queryByText(/12 active, including 2 fill-ins/)).not.toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "Copy join instructions" }),
    );
    expect(
      await screen.findByText("Join instructions copied."),
    ).toBeInTheDocument();
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(
      expect.stringContaining(".it, .mptm"),
    );
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(
      expect.stringContaining("20 MiB"),
    );
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(
      expect.stringContaining("3. Make one track from the host pack"),
    );
  });

  it("shows the same optional-pack seed instruction in the list and the clipboard", async () => {
    setUrl("?demo=1&state=join-optional-pack&view=mission");
    render(<App />);
    const instruction =
      "Make one track and send it to the bot in a direct message before the seed deadline.";
    expect(await screen.findByText(instruction)).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "Copy join instructions" }),
    );
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(
      expect.stringContaining(instruction),
    );
  });

  it("uses seed intake wording in async join copy", async () => {
    setUrl("?demo=1&view=setup&step=review&state=async");
    render(<App />);
    expect(
      await screen.findByText(/before the host closes seed intake/),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Round 1/)).not.toBeInTheDocument();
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
      screen.getByText(/1\. In the server, run \/swap join\./),
    ).toBeInTheDocument();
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
      screen.getByRole("button", { name: /start setup/i }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /start setup/i }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "Event setup" }),
    ).toBeInTheDocument();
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
      target: { value: "S7F3A" },
    });
    expect(screen.getByText("2 of 14 entries")).toBeInTheDocument();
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

  it("shows the backup card and opens the restore wizard in settings", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expect(
      await screen.findByRole("heading", { name: "Backups and restore" }),
    ).toBeInTheDocument();
    expect(await screen.findByText("4 backups")).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "Restore from a backup" }),
    );
    expect(
      await screen.findByRole("dialog", { name: "Restore from a backup" }),
    ).toBeInTheDocument();
    await waitFor(() =>
      expect(
        document.querySelector(".page-header__actions")?.textContent ?? "",
      ).not.toContain("Reconnect bot"),
    );
  });

  it("replaces a stale online badge with Bot stopped after a restore", async () => {
    setUrl("?demo=1&view=settings&scroll=backups");
    render(<App />);
    await screen.findByRole("heading", { name: "Backups and restore" });
    expect(await screen.findByText("Swap backups")).toBeInTheDocument();
    expect(document.querySelector(".statusbar__bot")).toHaveTextContent(
      "Bot online",
    );
    fireEvent.click(
      screen.getByRole("button", { name: "Restore from a backup" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Restore from a backup",
    });
    const check = await within(dialog).findByRole("button", {
      name: "Check backup",
    });
    fireEvent.click(check);
    const input = await within(dialog).findByLabelText("Confirmation");
    fireEvent.change(input, { target: { value: "RESTORE" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Restore" }));

    await within(dialog).findAllByText(/The bot is off/i);
    expect(document.querySelector(".statusbar__bot")).toHaveTextContent(
      "Bot off",
    );
    expect(document.querySelector(".statusbar__bot")).not.toHaveTextContent(
      "Bot online",
    );
    expect(screen.getAllByText("Offline").length).toBeGreaterThan(0);
  });

  it("shows a foreign bot lock in the shell and gateway", async () => {
    setUrl("?demo=1&view=settings&backup=foreign&scroll=backups");
    render(<App />);
    await screen.findByText("Another computer");
    await waitFor(() =>
      expect(document.querySelector(".statusbar__bot")).toHaveTextContent(
        "Bot lock held by another computer",
      ),
    );
    expect(document.querySelector(".statusbar__bot")).not.toHaveTextContent(
      "Bot online",
    );
    expect(screen.getAllByText("Offline").length).toBeGreaterThan(0);
    expect(
      screen.getByText(/while another computer holds the bot lock/i),
    ).toBeInTheDocument();
    expect(
      document.querySelector(".page-header__actions")?.textContent ?? "",
    ).not.toContain("Reconnect bot");
  });

  it("shows a free bot lock as not started in the chrome", async () => {
    setUrl("?demo=1&view=mission&backup=no-lock");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    await waitFor(() =>
      expect(document.querySelector(".statusbar__bot")).toHaveTextContent(
        "Bot not started",
      ),
    );
    expect(document.querySelector(".statusbar__bot")).not.toHaveTextContent(
      "Bot online",
    );
    const sidebar = document.querySelector(".sidebar-bot");
    expect(sidebar).toHaveTextContent("Bot not started");
    await waitFor(() => expect(sidebar).toHaveTextContent("Monsquaz Bot"));
  });

  it("shows a lost bot lock as off in the chrome", async () => {
    setUrl("?demo=1&view=mission&backup=lost");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    await waitFor(() =>
      expect(document.querySelector(".statusbar__bot")).toHaveTextContent(
        "Bot off",
      ),
    );
    expect(document.querySelector(".statusbar__bot")).not.toHaveTextContent(
      "Bot online",
    );
  });

  it("blocks the bot start while a foreign lock is held", async () => {
    setUrl("?demo=1&view=settings&state=empty&backup=foreign&dialog=bot");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Connect the Discord bot",
    });
    expect(
      within(dialog).getAllByText(/Another computer holds the bot lock/i).length,
    ).toBeGreaterThan(0);
    expect(
      within(dialog).getByRole("button", { name: "Save connection" }),
    ).toBeDisabled();
  });

  it("shows unknown bot status instead of stale online", async () => {
    setUrl("?demo=1&view=settings&backup=status-error");
    render(<App />);
    await screen.findAllByText(/could not read the backup and bot lock status/i);
    await waitFor(() =>
      expect(document.querySelector(".statusbar__bot")).toHaveTextContent(
        "Bot status unknown",
      ),
    );
    expect(document.querySelector(".statusbar__bot")).not.toHaveTextContent(
      "Bot online",
    );
    expect(screen.getAllByText("Unknown").length).toBeGreaterThan(0);
  });

  it("says the own bot is online when the gateway is online", async () => {
    setUrl("?demo=1&view=settings&scroll=backups");
    render(<App />);
    await screen.findByText("Swap backups");
    expect(
      screen.getByText(/This computer holds the bot lock\. The bot is online\./i),
    ).toBeInTheDocument();
  });

  it("hides the backup-delete note when the delete button is hidden", async () => {
    setUrl("?demo=1&view=settings&backup=foreign&scroll=backups");
    render(<App />);
    await screen.findByText("Another computer");
    expect(
      screen.queryByRole("button", { name: "Delete all backups" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByText(/The app does not delete backups/i),
    ).not.toBeInTheDocument();
  });

  it("opens backups from the command palette", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    fireEvent.click(screen.getByRole("option", { name: /go to backups/i }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "Settings" }),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole("heading", { name: "Backups and restore" }),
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
    fireEvent.click(screen.getByRole("button", { name: "Event setup" }));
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
    fireEvent.click(screen.getByRole("button", { name: "Event setup" }));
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
    fireEvent.click(screen.getByRole("button", { name: "Event setup" }));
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
    expect(screen.getByRole("button", { name: "Continue" })).toHaveAttribute("aria-disabled", "true");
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
    fireEvent.click(screen.getByRole("button", { name: "Event setup" }));
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByRole("radio", { name: /Async/ }));
    fireEvent.change(screen.getByLabelText("Claim window"), {
      target: { value: "6" },
    });
    fireEvent.change(screen.getByLabelText("Claim reminder"), {
      target: { value: "6" },
    });
    expect(screen.getByRole("button", { name: "Continue" })).toHaveAttribute("aria-disabled", "true");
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

  it("uses roster lookup groups and disables the manual fields", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Event setup" }));
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(screen.getByLabelText("People per group")).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(await screen.findByText("From the locked roster")).toBeInTheDocument();
  });

  it("filters the participant roster", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Participants" }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "Participants" }),
    ).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Search participants"), {
      target: { value: "Noor" },
    });
    expect(screen.getByText("1 of 12")).toBeInTheDocument();
  });

  it("pauses a participant from the roster", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Participants" }));
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    fireEvent.click(screen.getByRole("button", { name: "Pause Noor" }));
    expect(
      await screen.findByText(/the participant is paused/i),
    ).toBeInTheDocument();
  });

  it("clears the expiry strikes when the host resumes a participant", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Participants" }));
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    expect(screen.getByText("2 expired offers")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Resume Ari" }));
    expect(screen.queryByText("2 expired offers")).not.toBeInTheDocument();
    expect(
      await screen.findByText(/expiry strikes and the cooldown are cleared/i),
    ).toBeInTheDocument();
  });

  it("marks a participant as left only after two confirmations", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Participants" }));
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    fireEvent.click(screen.getByRole("button", { name: "Mark Noor as left" }));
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
    fireEvent.click(screen.getByRole("button", { name: "Participants" }));
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    fireEvent.click(screen.getByRole("button", { name: "Mark Noor as left" }));
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(
      screen.queryByText(/held track is skipped now/i),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByText(/the participant left the event/i),
    ).not.toBeInTheDocument();
  });

  it("asks a left participant back only after two confirmations", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Participants" }));
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    const [restore] = screen.getAllByRole("button", { name: /^Restore / });
    fireEvent.click(restore);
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
    fireEvent.click(screen.getByRole("button", { name: "Schedule" }));
    expect(
      await screen.findByRole("heading", { level: 1, name: "Schedule planner" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Fun score")).toBeInTheDocument();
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
    expect(screen.queryByText("Fun score")).not.toBeInTheDocument();
    expect(screen.queryByText("Groups")).not.toBeInTheDocument();
    expect(document.querySelectorAll(".matrix__row--match").length).toBe(0);
    expect(
      screen.queryByRole("button", { name: "Group A" }),
    ).not.toBeInTheDocument();
  });

  it("filters the planner by group and shows the rotation phases", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Schedule" }));
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    expect(screen.getByText(/Phase 1 · rounds/)).toBeInTheDocument();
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
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Schedule" }));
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
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Schedule" }));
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
      "8142276040001",
    );
    expect(screen.getByLabelText("Reveal channel")).toHaveValue(
      "8142276040002",
    );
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
    await screen.findByText(/token accepted/i);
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
    fireEvent.click(
      screen.getByRole("checkbox", { name: /use this session only/i }),
    );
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
      (await screen.findAllByRole("button", { name: "Add bot token" })).length,
    ).toBeGreaterThan(0);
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

describe("classic seed round", () => {
  it("opens Round 1 after the host uploads a pack", async () => {
    setUrl("?demo=1&state=seed-setup&view=mission");
    render(<App />);
    expect(
      await screen.findByRole("heading", { name: "Round 1 · Seed round" }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Upload host pack…" }));
    expect(
      await screen.findByText("demo-pack.zip · 11.8 MiB"),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Open Round 1" }));
    expect(
      await screen.findByText("Round 1 is open. The pack is queued for delivery."),
    ).toBeInTheDocument();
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
      within(dialog).getByText(/The seed round stops and the roster locks/),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", { name: "Cancel" }),
    ).toHaveFocus();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Close and lock roster" }),
    );
    expect(
      await screen.findByText(/Seed round closed\./),
    ).toBeInTheDocument();
  });

  it("shows the late seed facts as a labelled block", async () => {
    setUrl("?demo=1&state=join-late&view=mission");
    render(<App />);
    expect(await screen.findByText("Adds")).toBeInTheDocument();
    expect(screen.getByText("1 track and 1 person")).toBeInTheDocument();
    expect(screen.getByText("Effect")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Accept late seed S9X2Q from Tove" }),
    ).not.toHaveAttribute("aria-disabled");
  });

  it("moves the next action from lock to the late seed decision", async () => {
    setUrl("?demo=1&state=join-late&view=mission");
    render(<App />);
    expect(
      await screen.findByRole("button", { name: "Decide the late seed" }),
    ).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "Decide the late seed" }),
    );
    await waitFor(() =>
      expect(
        screen.getByRole("heading", { name: "Round 1 · Seed round" }),
      ).toHaveFocus(),
    );
  });

  it("confirms decline and moves focus to the next decision", async () => {
    setUrl("?demo=1&state=active-late&view=mission");
    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Decline late seed S9X2Q from Tove",
      }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Decline Tove's late seed?",
    });
    expect(
      within(dialog).getByRole("button", { name: "Cancel" }),
    ).toHaveFocus();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Decline seed" }),
    );
    expect(
      await screen.findByText("Tove's late seed declined."),
    ).toBeInTheDocument();
  });

  it("renders a standing late-seed card in the active event", async () => {
    setUrl("?demo=1&state=active-late&view=mission");
    render(<App />);
    const heading = await screen.findByRole("heading", { name: "Late seeds" });
    fireEvent.click(
      screen.getByRole("button", { name: "Decide the late seed" }),
    );
    await waitFor(() => expect(heading).toHaveFocus());
    expect(
      screen.getByRole("button", { name: "Accept late seed S9X2Q from Tove" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Decline late seed S9X2Q from Tove" }),
    ).toBeInTheDocument();
  });

  it("shows the async late seed decision once", async () => {
    setUrl("?demo=1&state=async-late&view=mission");
    render(<App />);
    expect(
      await screen.findAllByRole("button", {
        name: "Accept late seed S9X2Q from Tove",
      }),
    ).toHaveLength(1);
    expect(
      screen.getAllByRole("button", { name: "Decline late seed S9X2Q from Tove" }),
    ).toHaveLength(1);
  });

  it("keeps blocked late seed accept focusable with the reason", async () => {
    setUrl("?demo=1&state=join-late-blocked&view=mission");
    render(<App />);
    const accept = await screen.findByRole("button", {
      name: "Accept late seed S9X2Q from Tove",
    });
    expect(accept).toHaveAttribute("aria-disabled", "true");
    expect(accept).not.toBeDisabled();
    expect(accept).toHaveAttribute(
      "aria-describedby",
      "late-async-late-seed-1-reason",
    );
    expect(
      screen.getByText(/claim cap reached/),
    ).toBeInTheDocument();
    fireEvent.click(accept);
    expect(screen.queryByText(/late seed accepted/i)).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Decline late seed S9X2Q from Tove" }),
    ).toBeInTheDocument();
  });

  it("blocks reveal in the confirm dialog while a late seed is pending", async () => {
    setUrl(
      "?demo=1&state=reveal-late-blocked&view=mission&dialog=reveal",
    );
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Reveal the event?",
    });
    const reveal = within(dialog).getByRole("button", {
      name: "Reveal event",
    });
    expect(reveal).toHaveAttribute("aria-disabled", "true");
    expect(
      within(dialog).getByText(/pending seed blocks the reveal/i),
    ).toBeInTheDocument();
  });

  it("names the resume fix for an inactive async event", async () => {
    setUrl("?demo=1&state=async-paused-late-blocked&view=mission");
    render(<App />);
    expect(
      await screen.findByText(/Start the event, then accept this seed\./),
    ).toBeInTheDocument();
  });

  it("blocks reveal while a late seed is pending", async () => {
    setUrl("?demo=1&state=reveal-late-blocked&view=mission");
    render(<App />);
    const reveal = await screen.findByRole("button", {
      name: "Reveal event",
    });
    expect(reveal).toHaveAttribute("aria-disabled", "true");
    expect(
      screen.getAllByText(/pending seed blocks the reveal/i).length,
    ).toBeGreaterThan(0);
    expect(
      screen.getByRole("button", { name: "Decline late seed S9X2Q from Tove" }),
    ).toBeInTheDocument();
  });

  it("blocks publish in the reveal dialog for a pending late seed", async () => {
    setUrl(
      "?demo=1&view=reveal&state=reveal-late-blocked&dialog=publish&stream=0",
    );
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Publish the reveal?",
    });
    const publish = within(dialog).getByRole("button", {
      name: "Publish reveal",
    });
    expect(publish).toHaveAttribute("aria-disabled", "true");
    expect(
      within(dialog).getAllByText(
        /Accept or decline the late seeds in Mission control/,
      ).length,
    ).toBe(1);
  });

  it("names the publish block on the reveal page", async () => {
    setUrl("?demo=1&view=reveal&state=reveal-late-blocked&stream=0");
    render(<App />);
    const publish = await screen.findByRole("button", {
      name: "Publish reveal",
    });
    expect(publish).toHaveAttribute("aria-disabled", "true");
    expect(publish).toHaveAttribute(
      "aria-describedby",
      "publish-late-seed-reason",
    );
    expect(
      screen.getByText(
        "Accept or decline the late seed in Mission control. A pending seed blocks the reveal.",
      ),
    ).toBeInTheDocument();
  });

  it("shows a classic blocked late seed with a primary decline", async () => {
    setUrl("?demo=1&state=classic-late-blocked&view=mission");
    render(<App />);
    expect(
      await screen.findByRole("button", {
        name: "Decline late seed S9X2Q from Tove",
      }),
    ).toHaveClass("button--primary");
    expect(
      screen.getByText(/Tove cannot join:/),
    ).toBeInTheDocument();
  });

  it("shows no Round 1 in the async seed card", async () => {
    setUrl("?demo=1&state=seed-setup-async&view=mission");
    render(<App />);
    expect(
      await screen.findByRole("heading", { name: "Seed intake" }),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Round 1/)).not.toBeInTheDocument();
  });

  it("names the required pack and the optional pack", async () => {
    setUrl("?demo=1&state=seed-setup-required-missing&view=mission");
    render(<App />);
    expect(
      await screen.findByText("The host pack is required. Upload it to open Round 1."),
    ).toBeInTheDocument();
    expect(screen.queryByText(/pack-demo/)).not.toBeInTheDocument();
    expect(
      screen.queryByText(/12 active, including 2 fill-ins/),
    ).not.toBeInTheDocument();
    cleanup();
    setUrl("?demo=1&state=seed-setup-optional-missing&view=mission");
    render(<App />);
    expect(
      await screen.findByText(/optional and not uploaded/),
    ).toBeInTheDocument();
    expect(
      screen.getByText("No pack required. Upload one if you want to share the pack."),
    ).toBeInTheDocument();
  });
});

describe("flexible participation", () => {
  it("shows the coverage gaps from a flexible plan", async () => {
    setUrl("?demo=1&state=flexible&view=plan");
    render(<App />);
    expect(
      await screen.findByText("2 assignments are empty."),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/A handoff cap is lower than the exchange count./),
    ).toBeInTheDocument();
  });
});

describe("async queue", () => {
  it("shows the queue coverage and dispatches a wave", async () => {
    setUrl("?demo=1&state=async&view=mission");
    render(<App />);
    expect(
      await screen.findByRole("heading", { name: "Async queue" }),
    ).toBeInTheDocument();
    expect(screen.getByText(/64 of 132/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Send offers now" }));
    expect(
      await screen.findByText("Wave dispatched. 4 offers queued."),
    ).toBeInTheDocument();
  });
});


  it("sets the fill-in flow and both fill-in windows", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Event setup" }));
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

  it("reorders and removes people from the fill-in offer list", async () => {
    setUrl("?demo=1&dialog=fillin");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const dialog = await screen.findByRole("dialog", { name: "Assign a fill-in" });
    fireEvent.change(within(dialog).getByLabelText("Track code"), {
      target: { value: "S7F3A" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Find people" }));
    const person = await within(dialog).findByLabelText("Person");
    await within(dialog).findByRole("option", { name: /Tove/ });
    fireEvent.change(person, { target: { value: "user-08" } });
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Add to offer list" }),
    );
    fireEvent.change(person, { target: { value: "user-04" } });
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Add to offer list" }),
    );
    expect(
      within(dialog).getByText(/6-hour claim window/),
    ).toBeInTheDocument();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Move Tove down" }),
    );
    const list = within(dialog).getByRole("list");
    expect(within(list).getAllByRole("listitem")[0]).toHaveTextContent("Jules");
    fireEvent.click(
      within(dialog).getByRole("button", {
        name: "Remove Jules from the offer list",
      }),
    );
    expect(within(list).queryByText(/Jules/)).not.toBeInTheDocument();
  });


  it("shows the fill-in branch of the leave dialog", async () => {
    setUrl("?demo=1&view=people&dialog=leave&person=fillin");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: /Mark Jules as left/,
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
