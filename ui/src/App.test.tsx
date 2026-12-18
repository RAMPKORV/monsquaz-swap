import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import App, { lifecycleState, mergeBotSettings, toastTone } from "./App";
import type { HostSettings } from "./types";
import { openUrl } from "@tauri-apps/plugin-opener";
import { demoMissionControl, demoSetup } from "./data/demo";
import { resetDemoEvent } from "./data/demoStore";
import { nowSecs, zonedEpoch } from "./format";
import {
  createEvent,
  loadAuditLog,
  loadMissionControl,
  loadRevealPackage,
  resetDemoPlan,
  resetDemoReveal,
  sendTestNotification,
} from "./data/client";
import type { AuditEntry } from "./types";

// Keep every client call real, except that a test can make the notification
// test succeed or fail on demand.
vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return {
    ...original,
    createEvent: vi.fn(original.createEvent),
    loadAuditLog: vi.fn(original.loadAuditLog),
    loadMissionControl: vi.fn(original.loadMissionControl),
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

/** The People row of one person. Other rows can name the person in "Priya's track". */
function personRow(name: string): HTMLElement {
  return screen.getByText(name, { selector: ".person-name strong" }).closest("tr")!;
}

function setUrl(search: string) {
  window.history.pushState({}, "", `/${search}`);
}

/** An expected state is never an error: no code, no retry, no report link. */
function expectNoErrorState() {
  expect(screen.queryByText("Couldn't start")).not.toBeInTheDocument();
  expect(screen.queryByText("MSW-UI-001")).not.toBeInTheDocument();
  expect(document.querySelector(".state-panel--error")).toBeNull();
}

// A real mouse sends pointerdown before click. A menu item must survive that
// press and still run its command (MSW-205).
function pressWithMouse(element: HTMLElement) {
  fireEvent.pointerDown(element);
  fireEvent.click(element);
}

async function openParticipantMenu() {
  fireEvent.click(await screen.findByRole("button", { name: /Participants/ }));
  await screen.findByRole("heading", { level: 1, name: /Participants/ });
  fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
  return screen.getByRole("menu");
}

// MSW-277: the preview applies no participant action, so each of these says
// the one truth line instead of claiming a change.
const rowMenuCases = [
  {
    scenario: "?demo=1",
    item: "Pause offers",
    effect: /this changes nothing here/i,
  },
  {
    scenario: "?demo=1&state=expiry",
    item: "Resume offers",
    effect: /this changes nothing here/i,
  },
  {
    scenario: "?demo=1",
    item: "Mark as left…",
    // The dialog states the consequence before it asks for the confirmation.
    effect: /No one is editing|goes back to the queue unchanged|is not editing a track now/i,
  },
  {
    scenario: "?demo=1&state=leave",
    item: "Restore",
    effect: /the bot sends one DM/i,
  },
  {
    scenario: "?demo=1&state=join-phase",
    item: "Away dates (auto-resume)",
    effect: /Away dates for Noor/i,
  },
];

beforeEach(() => {
  window.sessionStorage.clear();
  resetDemoReveal();
  resetDemoPlan();
  resetDemoEvent();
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
  // scenario: The bot row agrees with the gateway
  it("agrees with the gateway when this computer runs the bot", async () => {
    setUrl("?demo=1&view=settings");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expect(await screen.findByText("Bot runs on")).toBeInTheDocument();
    expect(await screen.findByText(/^This computer runs the bot\. Checked /)).toBeInTheDocument();
    expect(screen.queryByText(/not online/i)).not.toBeInTheDocument();
    // R1 #13: a connected bot needs no reconnect; the header button manages it.
    expect(screen.getAllByRole("button", { name: "Manage bot" })).toHaveLength(1);
  });

  it("shows one current marker and a plain top bar on first run", async () => {
    setUrl("?demo=1&view=mission&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Set up Monsquaz Swap" });
    expect(document.querySelector(".topbar__event")).toHaveTextContent(/^No event yet$/);
    expect(document.querySelectorAll(".nav-item__marker--current")).toHaveLength(0);
    expect(document.querySelector(".band--flat")).not.toBeNull();
    expect(screen.queryByText(/only step that needs Discord/)).not.toBeInTheDocument();
  });

  // scenario: The bot status control shows only the bot state
  it("tells mission control when another computer runs the bot", async () => {
    setUrl("?demo=1&view=mission&backup=foreign");
    render(<App />);
    expect(
      await screen.findByRole("heading", { level: 2, name: "Another computer runs the bot" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Bot / })).toHaveTextContent("Bot elsewhere");
  });

  it("says once that a restore stopped the bot and shows it off everywhere", async () => {
    setUrl("?demo=1&view=settings&dialog=restore&restore=done");
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: "Backup restored" });
    expect(dialog).toHaveTextContent(
      /If it does not start, Check again and Take over are on the Bot runs on row\./,
    );
    expect(within(dialog).getByRole("button", { name: "Check again" })).toBeInTheDocument();
    // The bot is off: one sentence in the dialog, not three.
    expect(within(dialog).getAllByText(/bot is off|stopped the bot/i)).toHaveLength(1);
    await waitFor(() =>
      expect(screen.getByRole("button", { name: /^Bot / })).toHaveTextContent("Bot stopped"),
    );
    const card = screen.getByRole("region", { name: /Discord connection/ });
    expect(within(card).getByText("Stopped")).toBeInTheDocument();
    expect(within(card).queryByText("Connected")).toBeNull();
  });

  it("says when the bot status was lost or is free", async () => {
    setUrl("?demo=1&view=mission&backup=lost");
    const { unmount } = render(<App />);
    expect(
      await screen.findByRole("heading", { level: 2, name: "Another computer took over the bot" }),
    ).toBeInTheDocument();
    unmount();
    setUrl("?demo=1&view=mission&backup=no-lock");
    render(<App />);
    expect(
      await screen.findByRole("heading", { level: 2, name: "The bot is not running" }),
    ).toBeInTheDocument();
  });

  it("shows one plain Bot row in Settings", async () => {
    setUrl("?demo=1&view=settings&backup=lost");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expect(
      await screen.findByText(
        /Another computer took over the bot\. The bot stopped on this computer\./,
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText("Gateway")).not.toBeInTheDocument();
    expect(screen.queryByText("Not started")).not.toBeInTheDocument();
  });
  // scenario: The app shows one bot state on every surface

  it("reports one bot state on the pill, the chip, the bot row, and the restore card", async () => {
    const cases = [
      {
        url: "?demo=1&view=settings&dialog=restore&restore=done",
        kind: "restored",
        pill: "Bot stopped",
        chip: "Stopped",
        detail: /The restore stopped the bot\. Start it again/i,
        restoreCard: true,
      },
      {
        url: "?demo=1&bot=0&view=settings&dialog=restore&restore=done",
        kind: "restored-no-token",
        pill: "No bot key",
        chip: "No bot key",
        detail: /The restore stopped the bot\. This computer has no bot key/i,
        restoreCard: true,
      },
      {
        url: "?demo=1&state=offline&view=settings",
        kind: "rejected-key",
        pill: "Bot key rejected",
        chip: "Key rejected",
        detail: /Discord rejected the bot key/i,
        restoreCard: false,
      },
      {
        url: "?demo=1&view=settings&backup=foreign",
        kind: "locked-elsewhere",
        pill: "Bot elsewhere",
        chip: "Another computer",
        detail: /Another computer runs the bot/i,
        restoreCard: false,
      },
    ];
    for (const item of cases) {
      setUrl(item.url);
      const { unmount } = render(<App />);
      await screen.findByRole("heading", { level: 1, name: "Settings" });
      const dialog = item.restoreCard
        ? await screen.findByRole("dialog", { name: "Backup restored" })
        : null;
      const pill = document.querySelector(".status-chip");
      expect(pill).toHaveAttribute("data-bot-state", item.kind);
      expect(pill).toHaveTextContent(item.pill);
      const connection = screen.getByRole("region", {
        name: /Discord connection/,
      });
      expect(connection).toHaveAttribute("data-bot-state", item.kind);
      expect(within(connection).getByText(item.chip)).toBeInTheDocument();
      expect(within(connection).getByText(item.detail)).toBeInTheDocument();
      expect(document.querySelector(".backup-card")).toHaveAttribute("data-bot-state", item.kind);
      if (dialog) {
        expect(within(dialog).getByText(item.detail)).toBeInTheDocument();
      }
      unmount();
    }
  });

  it("shows only the bot state in the status pill", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const pill = screen.getByRole("button", { name: /^Bot / });
    expect(pill).toHaveTextContent(/^Bot ok$/);
    expect(pill.textContent).not.toMatch(/R\d|Round/);
  });

  it("keeps Event facts to facts", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const facts = screen.getByRole("complementary", { name: "Event facts" });
    expect(within(facts).queryByRole("button", { name: "App settings" })).not.toBeInTheDocument();
  });

  // MSW-238: the same two names on the setup card and in Event facts.
  it("names a rounds event Mode Rounds", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const facts = screen.getByRole("complementary", { name: "Event facts" });
    const mode = within(facts).getByText("Mode").closest("div")!;
    expect(within(mode).getByText("Rounds")).toBeInTheDocument();
    expect(facts.textContent).not.toMatch(/Classic|Async/);
  });

  it("names a queue event Mode Queue", async () => {
    setUrl("?demo=1&state=queue&view=mission");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    const facts = screen.getByRole("complementary", { name: "Event facts" });
    const mode = within(facts).getByText("Mode").closest("div")!;
    expect(within(mode).getByText("Queue")).toBeInTheDocument();
    expect(facts.textContent).not.toMatch(/Classic|Async/);
  });

  it("offers the two mode names on the setup card", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.getByRole("radio", { name: /^Rounds/ })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: /^Queue/ })).toBeInTheDocument();
    expect(screen.queryByRole("radio", { name: /^Classic/ })).toBeNull();
    expect(screen.queryByRole("radio", { name: /^Async/ })).toBeNull();
  });

  it("keeps the rounds name in the help, the review, and the locked row", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup");
    const { unmount } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(document.body.textContent).not.toMatch(/Classic events/);
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    const reviewMode = screen.getByText("Event mode").closest("div")!;
    expect(within(reviewMode).getByText("Rounds")).toBeInTheDocument();
    expect(within(reviewMode).queryByText("Classic")).toBeNull();
    unmount();

    // D-122: the locked page shows the same mode choice, read-only.
    setUrl("?demo=1&view=setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const rounds = screen.getByRole("radio", { name: /^Rounds/ });
    expect(rounds).toBeChecked();
    expect(rounds).toBeDisabled();
    expect(screen.queryByRole("radio", { name: /^Classic/ })).toBeNull();
  });

  it("names the real swap cadence, never a literal K", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup&step=2");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    // D-118: one cadence, stated as a line; no picker.
    expect(screen.queryByLabelText("Swap cadence")).toBeNull();
    expect(document.body.textContent).not.toMatch(/\bK rounds\b|Every K\b/);
    expect(document.getElementById("cadence-help")).toHaveTextContent(
      /^Groups swap every (\d+ rounds?|round|few rounds\. The round count sets how often)\.?/,
    );
  });

  it("explains a blocked Continue and offers Edit on each review row", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup");
    const { unmount } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    // Step 1 has no Back.
    expect(screen.queryByRole("button", { name: "Back" })).toBeNull();
    fireEvent.change(screen.getByLabelText("Event name"), { target: { value: "" } });
    const next = screen.getByRole("button", { name: "Review settings" });
    expect(next).toBeDisabled();
    expect(document.getElementById(next.getAttribute("aria-describedby") ?? "")).toHaveTextContent(
      "Add an event name to continue.",
    );
    unmount();
    setUrl("?demo=1&view=setup&state=seed-setup&step=review");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    // D-122: edit shares the create review: one Edit back to the fields.
    expect(screen.getAllByRole("button", { name: /^Edit / })).toHaveLength(1);
    // D-117: the starter pack row says pack or no pack, never a type.
    expect(screen.queryByText("Starter pack type")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Edit Event name" }));
    expect(
      await screen.findByRole("heading", { level: 2, name: "Event settings" }),
    ).toBeInTheDocument();
  });

  it("shows the status that matters and the claim cap column", async () => {
    setUrl("?demo=1&view=people");
    const { unmount } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    // R1 #11: every row shares the cap, so it shows once in the totals line
    // and the column of one repeated number goes.
    expect(screen.queryByRole("columnheader", { name: "Claim cap" })).toBeNull();
    expect(screen.getByLabelText("Participant totals")).toHaveTextContent("edits up to 11 tracks");
    // The menu says what each action does to offers.
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    // D-125: a running event has no away dates. The row points to Pause offers.
    expect(
      screen.getByRole("menuitem", { name: /^Away dates \(before the lock\)/ }),
    ).toBeDisabled();
    expect(
      screen.getByText(/Use Pause offers to hold this person's offers now/),
    ).toBeInTheDocument();
    expect(screen.queryByRole("menuitem", { name: "Away dates (auto-resume)" })).toBeNull();
    expect(screen.getByRole("menuitem", { name: "Pause offers" })).toBeInTheDocument();
    fireEvent.keyDown(document, { key: "Escape" });
    // Hana holds an overdue track in the default demo.
    const hana = personRow("Hana");
    expect(within(hana).getByText("Late")).toBeInTheDocument();
    // D-118: Priya's request for more time waits for the host, so her turn
    // is past its deadline too: Late, not a plain Ready.
    const priya = personRow("Priya");
    expect(within(priya).getByText("Late")).toBeInTheDocument();
    // One legend explains every chip, one definition for each shown status.
    const legend = screen.getByLabelText("Status legend");
    expect(legend).toHaveTextContent(
      "Waiting for a turn: has no turn now and can get the next offer.",
    );
    expect(legend).toHaveTextContent("Submitted: sent the file for this turn.");
    expect(legend).toHaveTextContent("Editing: holds a turn now.");
    expect(legend).toHaveTextContent("Late: holds a turn past its due time.");
    // D-117: an expired offer is not a status.
    expect(legend).not.toHaveTextContent("Offer expired");
    expect(legend).toHaveTextContent("Paused: the host paused their offers.");
    expect(legend).toHaveTextContent("Left: left the event and can be asked back.");
    expect(legend).toHaveTextContent("Removed: the host removed them from the event.");
    expect(legend).not.toHaveTextContent("due now");
    unmount();
    setUrl("?demo=1&view=people&state=expiry");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    expect(screen.queryAllByText("Offer expired")).toHaveLength(0);
  });

  it("uses the event claim cap for a queue event", async () => {
    setUrl("?demo=1&view=people&state=queue");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    // MSW-285: the queue event's own cap is 4, never the stored 20.
    expect(screen.getByLabelText("Participant totals")).toHaveTextContent("claim cap 4");
  });

  // TODO(scenario): map "The people table names the track, the round, and the due time" after approval.
  it("shows what each person holds and nudges one person once", async () => {
    setUrl("?demo=1&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    expect(screen.getByRole("columnheader", { name: /Holding/ })).toBeInTheDocument();
    const priya = personRow("Priya");
    // D-113: the cell names the seed owner, never the code.
    expect(within(priya).getByText(/Zeynep's track/)).toBeInTheDocument();
    expect(priya).not.toHaveTextContent("SUENNZ");
    expect(within(priya).getByText(/Round 3/)).toBeInTheDocument();
    expect(within(priya).getByText(/^Due /)).toBeInTheDocument();
    // The bulk label counts the people who need a nudge, not the roster.
    expect(screen.getByRole("button", { name: "Nudge 2 people" })).toBeInTheDocument();
    fireEvent.click(within(priya).getByRole("button", { name: "Nudge" }));
    await screen.findByText("One nudge sent. It says what is due, when, and the one file to send.");
    // The row settles after the send; under a loaded suite the re-render can
    // land a tick after the toast, so wait for the settled state.
    // The row can be replaced by the answer, so query it again each time.
    await waitFor(
      () =>
        expect(within(personRow("Priya")).getByRole("button", { name: "Nudge" })).toBeDisabled(),
      { timeout: 5_000 },
    );
    expect(
      within(personRow("Priya")).getByText(
        "You nudged this turn recently. One nudge for each turn.",
      ),
    ).toBeInTheDocument();
    // A second press is refused: the button is off, and the count drops.
    expect(screen.getByRole("button", { name: "Nudge 1 person" })).toBeInTheDocument();
    // The limit is per person and per turn.
    const hana = personRow("Hana");
    expect(within(hana).getByRole("button", { name: "Nudge" })).toBeEnabled();
  });

  // TODO(scenario): map "The add dialog refuses a person who breaks the plan" after approval.
  it("refuses an infeasible add with the reason", async () => {
    setUrl("?demo=1&view=people&state=not-started&dialog=add-person&person=1184276030002");
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: "Add a person" });
    // A refused add names the reason, not a start that will not happen.
    await within(dialog).findByText("Mira has seen no tracks, so no track is closed to Mira.");
    expect(within(dialog).queryByText(/starts at/)).toBeNull();
    expect(dialog).toHaveTextContent("History is unchanged. Past credits keep their names.");
    const reason = await within(dialog).findByRole("alert");
    expect(reason).toHaveTextContent("A strict plan gives every person one track in every round.");
    const add = within(dialog).getByRole("button", { name: "Add Mira" });
    expect(add).toBeDisabled();
    expect(add).toHaveAttribute("aria-describedby", "add-person-check-reason");
    expect(dialog).toHaveTextContent("A strict plan gives every person one track in every round.");
  });

  // TODO(scenario): map "An active event adds a fill-in for the next round" after approval.
  it("adds a fill-in during an active event", async () => {
    setUrl("?demo=1&view=people&dialog=add-person&person=1184276030002");
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: "Add a person" });
    await within(dialog).findByText("Mira starts at Round 4.");
    expect(dialog).toHaveTextContent("Mira takes fill-in turns, because the plan is set.");
    expect(within(dialog).queryByRole("alert")).toBeNull();
    fireEvent.click(within(dialog).getByRole("button", { name: "Add Mira" }));
    await screen.findByText("Mira is in for the rounds ahead.");
  });

  // TODO(scenario): map "Every disabled mid-event control names its reason" after approval.
  it("names why Add is off before a person is chosen", async () => {
    setUrl("?demo=1&view=people&dialog=add-person");
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: "Add a person" });
    const add = within(dialog).getByRole("button", { name: "Add person" });
    expect(add).toBeDisabled();
    expect(add).toHaveAttribute("aria-describedby", "add-person-confirm-help");
    expect(within(dialog).getByText("Choose a person first.")).toBeInTheDocument();
  });

  // TODO(scenario): map "A new person joins the rounds that have not opened" after approval.
  it("adds a person when the plan can take them", async () => {
    setUrl("?demo=1&view=people&state=flexible&dialog=add-person&person=1184276030002");
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: "Add a person" });
    await within(dialog).findByText("Mira starts at Round 2.");
    expect(within(dialog).queryByRole("alert")).toBeNull();
    fireEvent.click(within(dialog).getByRole("button", { name: "Add Mira" }));
    await screen.findByText("Mira is in for the rounds ahead.");
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Add a person" })).toBeNull());
  });

  it("clears the picked person and the plan check when Add a person is cancelled", async () => {
    setUrl("?demo=1&view=people&state=flexible&dialog=add-person&person=1184276030002");
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: "Add a person" });
    await within(dialog).findByText("Mira starts at Round 2.");
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    // The URL prefill is a review aid; a real host has none. Remove it so a
    // stale pick would show itself when the dialog opens again.
    const url = new URL(window.location.href);
    url.searchParams.delete("person");
    window.history.replaceState({}, "", `${url.pathname}${url.search}`);
    fireEvent.click(screen.getByRole("button", { name: "Add a person" }));
    const reopened = await screen.findByRole("dialog", { name: "Add a person" });
    expect(within(reopened).getByRole("button", { name: "Add person" })).toBeDisabled();
    expect(within(reopened).queryByText(/Mira starts at/)).toBeNull();
  });

  // TODO(scenario): map "Screen sharing hides the track code" after approval.
  // scenario: Hide names masks every seed owner for screen sharing
  it("hides the seed owner names when the host hides names", async () => {
    setUrl("?demo=1&view=people&hideNames=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    const priya = personRow("Priya");
    expect(within(priya).getByText(/a track · Round 3/)).toBeInTheDocument();
    expect(priya).not.toHaveTextContent("Zeynep");
    expect(priya).not.toHaveTextContent("SUENNZ");
    expect(screen.getByText(/Seed owner names are hidden/)).toBeInTheDocument();
    // R2 S2: the one switch is in the top bar.
    const toggle = within(document.querySelector<HTMLElement>(".topbar")!).getByRole("button", {
      name: "Hide names",
    });
    fireEvent.click(toggle);
    expect(within(priya).getByText(/Zeynep's track/)).toBeInTheDocument();
    // One switch for the app: mission control masks the names too.
    fireEvent.click(toggle);
    fireEvent.click(screen.getByRole("button", { name: /^Mission control/ }));
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(document.querySelector(".queue")?.textContent ?? "").not.toMatch(/'s track/);
  });

  // scenario: Recent activity names a track by its seed owner
  it("names the seed owner in Recent activity and hides it with Hide names", async () => {
    setUrl("?demo=1");
    const { unmount } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const list = () => document.querySelector(".activity-list")?.textContent ?? "";
    expect(list()).toMatch(/'s track/);
    expect(list()).not.toMatch(/\bS[0-9A-Z]{5}\b/);
    unmount();
    window.sessionStorage.removeItem("msw.hideNames");
    setUrl("?demo=1&hideNames=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(list()).not.toMatch(/'s track/);
    expect(list()).not.toMatch(/Zeynep|Priya|Kwame|Hana/);
    expect(list()).not.toMatch(/\bS[0-9A-Z]{5}\b/);
    expect(list()).toMatch(/a track|A track/);
  });

  // TODO(scenario): map "Every disabled mid-event control names its reason" after approval.
  it("adds a person in the join phase and in a live queue", async () => {
    setUrl("?demo=1&view=people&state=join-phase");
    const { unmount } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    const add = screen.getByRole("button", { name: "Add a person" });
    expect(add).toBeEnabled();
    fireEvent.click(add);
    expect(await screen.findByRole("dialog", { name: "Add a person" })).toHaveTextContent(
      "The person joins now. A seed file is optional.",
    );
    unmount();
    setUrl("?demo=1&view=people&state=queue");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    expect(screen.getByRole("button", { name: "Add a person" })).toBeEnabled();
  });

  // TODO(scenario): map "The claim cap dialog shows the derived cap" after approval.
  it("hides the claim cap change in a live round", async () => {
    setUrl("?demo=1&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Priya" }));
    expect(screen.queryByRole("menuitem", { name: "Change tracks to edit…" })).toBeNull();
  });

  it("offers the claim cap change before the schedule locks", async () => {
    setUrl("?demo=1&view=people&state=join-phase");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Priya" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Change tracks to edit…" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Tracks to edit for Priya",
    });
    expect(dialog).toHaveTextContent("Each person edits at most 5 tracks.");
    expect(within(dialog).getByLabelText("Tracks to edit")).toHaveAttribute("max", "5");
    expect(dialog).toHaveTextContent("Enter 5 to 5.");
  });

  it("counts and filters the status the roster shows", async () => {
    setUrl("?demo=1&view=people&state=expiry");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    // D-117: an expired offer is neither a status nor a total. Nine people
    // wait and one is paused; the demo overlay owns the matching totals.
    expect(screen.queryAllByText("Offer expired", { selector: ".status-chip span" })).toHaveLength(
      0,
    );
    const totals = screen.getByLabelText("Participant totals");
    expect(totals.textContent).not.toMatch(/expired/);
    expect(totals.textContent).toMatch(/1 paused/);
    const filter = screen.getByLabelText("Filter by status");
    expect(
      within(filter)
        .getAllByRole("option")
        .map((option) => option.getAttribute("value")),
    ).toEqual([
      "all",
      "Waiting for a turn",
      "Submitted",
      "Late",
      "Editing",
      "Paused",
      "Left",
      "Removed",
    ]);
    fireEvent.change(filter, { target: { value: "Waiting for a turn" } });
    expect(screen.getByText(/of 10$/).textContent).toBe("9 of 10");
  });

  it("exports the roster and keeps the join label, with no participant timezone", async () => {
    setUrl("?demo=1&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    // D-117: participants have no timezone the host must manage.
    expect(screen.queryByRole("columnheader", { name: "Timezone" })).toBeNull();
    expect(screen.getByRole("columnheader", { name: "Joined" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Export CSV" })).toBeInTheDocument();
  });

  it("states the gap and carries the held track to the fill-in flow", async () => {
    setUrl("?demo=1&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Priya" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Mark as left…" }));
    expect(
      screen.getByText("Before: Priya is editing Zeynep's track · Round 3."),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        "After: Zeynep's track has no one editing it in Round 3. You choose who takes the track.",
      ),
    ).toBeInTheDocument();
    // The row and the dialog name the same number.
    expect(
      screen.getByText(
        /^Tracks to edit: at most 11 planned turns\. A fill-in turn does not count\.$/,
      ),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Mark as left" }));
    expect(
      screen.getByText(
        "Mark Priya as left now? Zeynep's track then has no one editing it in Round 3. The chooser opens for that track.",
      ),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Mark as left and choose a fill-in" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Assign a fill-in",
    });
    const target = within(dialog).getByLabelText("Fill-in target");
    expect(within(target).getByText("Zeynep's track")).toBeInTheDocument();
    expect(within(target).getByText("3")).toBeInTheDocument();
  });

  it("states that a person with no track leaves no gap", async () => {
    setUrl("?demo=1&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Mark as left…" }));
    expect(
      screen.getByText(
        "Noor is not editing a track now. No round gets an empty spot from this change.",
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        /^Tracks to edit: at most 11 planned turns\. A fill-in turn does not count\.$/,
      ),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Mark as left" }));
    expect(screen.getByRole("button", { name: "Mark as left now" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /choose a fill-in/ })).toBeNull();
  });
  // scenario: The host uses a participant menu from the keyboard

  it("drives the row menu from the keyboard", async () => {
    setUrl("?demo=1&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    const trigger = screen.getByRole("button", { name: "Actions for Noor" });
    fireEvent.click(trigger);
    const menu = screen.getByRole("menu");
    expect(menu).toHaveAttribute("aria-labelledby", trigger.id);
    const items = within(menu).getAllByRole("menuitem");
    const enabled = items.filter((item) => !item.hasAttribute("disabled"));
    expect(document.activeElement).toBe(enabled[0]);
    fireEvent.keyDown(enabled[0]!, { key: "ArrowDown" });
    expect(document.activeElement).toBe(enabled[1]);
    fireEvent.keyDown(enabled[1]!, { key: "ArrowUp" });
    expect(document.activeElement).toBe(enabled[0]);
    fireEvent.keyDown(enabled[0]!, { key: "End" });
    expect(document.activeElement).toBe(enabled[enabled.length - 1]);
    expect(enabled[enabled.length - 1]).toHaveTextContent("Block…");
    fireEvent.keyDown(enabled[0]!, { key: "Tab" });
    await waitFor(() => expect(screen.queryByRole("menu")).not.toBeInTheDocument());
    expect(trigger).toHaveFocus();
  });

  it("keeps a row menu action after the pointer goes down", async () => {
    setUrl("?demo=1&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    const item = screen.getByRole("menuitem", { name: "Mark as left…" });
    // A real pointer fires pointerdown before the click. The portaled menu
    // must not close on its own item (MSW-219).
    fireEvent.pointerDown(item);
    fireEvent.click(item);
    expect(await screen.findByRole("dialog", { name: "Mark Noor as left" })).toBeInTheDocument();
  });

  it("announces the copied Discord ID", async () => {
    setUrl("?demo=1&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Copy Discord ID (for support)" }));
    expect(await screen.findByText("Noor's Discord ID is copied.")).toBeInTheDocument();
  });

  it("shows fill-ins as a badge and totals on one line", async () => {
    setUrl("?demo=1&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    expect(screen.queryByRole("columnheader", { name: "Role" })).not.toBeInTheDocument();
    expect(screen.queryByRole("columnheader", { name: "Claim cap" })).toBeNull();
    expect(screen.queryByText("All ready")).not.toBeInTheDocument();
    const totals = screen.getByLabelText("Participant totals");
    // The engine owns the totals: a fill-in is its own row, never active,
    // ready, or editing. Late and Editing are not Ready.
    expect(totals.textContent).toMatch(/^12 active/);
    // D-118: both open turns are past their deadline. D-117: a signup with
    // no first track is dropped, so the demo has no fill-in row.
    expect(totals.textContent).toMatch(/2 late/);
    expect(totals.textContent).not.toMatch(/editing|fill-in/);
    expect(totals.textContent).not.toMatch(/counted in the statuses above/);
  });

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
        name: "Hana missed the deadline for Kwame's track",
      }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Extend 6 hours" })).toBeInTheDocument();
  });

  // scenario: The host sees the round numbering
  it("shows the domain round numbering", async () => {
    setUrl("?demo=1&state=quiet");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const grid = screen.getByRole("region", { name: "Rounds" });
    expect(within(grid).getByText("R01 SEEDS")).toBeInTheDocument();
    expect(within(grid).getByText("R02")).toBeInTheDocument();
    expect(within(grid).getByText("R03")).toBeInTheDocument();
    // Prose outside the grid says "Round 4", never "R04". Round 3 is done.
    expect(screen.getByText("Round 4 is ready. Open it when you are.")).toBeInTheDocument();
    expect(document.querySelector(".queue")?.textContent ?? "").not.toMatch(/\bR0\d\b/);
    expect(within(grid).getByText("R04–R12")).toBeInTheDocument();
    expect(within(grid).getAllByText(/\d+\/12/).length).toBeGreaterThan(0);
    // The cell marks have a legend, and the status column has a header.
    const legend = within(grid).getByRole("list", { name: "Cell legend" });
    for (const name of ["Submitted", "Working", "Offered", "Gap"]) {
      expect(within(legend).getByText(name)).toBeInTheDocument();
    }
    expect(within(grid).getByText("Status")).toBeInTheDocument();
  });

  it("keeps the utilities outside the scrolling event zone", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const main = screen.getByRole("navigation", { name: "Main" });
    const event = screen.getByRole("navigation", { name: "Event" });
    const utilities = screen.getByRole("navigation", { name: "Utilities" });
    const scrollZone = event.closest(".sidebar__scroll");
    expect(scrollZone).not.toBeNull();
    expect(main.closest(".sidebar__top")).not.toBeNull();
    expect(utilities.closest(".sidebar__scroll")).toBeNull();
    const bottomZone = utilities.closest(".sidebar__bottom");
    expect(bottomZone).not.toBeNull();
    // The footer is a sibling of the scrolling zone, not inside it.
    expect(scrollZone?.parentElement).toBe(bottomZone?.parentElement);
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
      screen.getByRole("button", {
        name: /^(Open|Needs your decision): No one is editing Sofía's track in Round 3/,
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Appoint a fill-in" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Assign a fill-in",
    });
    expect(within(dialog).getByText("Sofía's track")).toBeInTheDocument();
    expect(dialog).not.toHaveTextContent("SV76T6");
    expect(within(dialog).getByText("Round")).toBeInTheDocument();
    expect(within(dialog).queryByLabelText("Track code")).not.toBeInTheDocument();
    expect(within(dialog).queryByLabelText("Round")).not.toBeInTheDocument();
    expect(within(dialog).queryByRole("button", { name: "Find people" })).not.toBeInTheDocument();
    expect(within(dialog).queryByText(/claim window/)).not.toBeInTheDocument();
    expect(
      await within(dialog).findByRole("button", { name: "Offer to Tove" }),
    ).toBeInTheDocument();
    // The default due time is the label itself; no "Default" word.
    expect(within(dialog).queryByText("Default")).not.toBeInTheDocument();
    expect(
      within(dialog).getByText(/The round deadline, or \d+ hours from now if that is later\./),
    ).toBeInTheDocument();
  });

  // scenario: The decision queue is empty
  it("shows the calm empty queue line", async () => {
    // The dense demo is an open round with no decision.
    setUrl("?demo=1&state=dense");
    render(<App />);
    await screen.findByRole("heading", { level: 1 });
    expect(screen.getByText(/Nothing needs you\. Round 6 closes/)).toBeInTheDocument();
  });

  // scenario: Mission control names the next round as the host task
  it("opens the next round from mission control", async () => {
    setUrl("?demo=1&state=round-ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(screen.getByText("Round 4 is ready. Open it when you are.")).toBeInTheDocument();
    expect(screen.queryByText(/Nothing needs you/)).not.toBeInTheDocument();
    const primary = screen.getByRole("button", { name: "Open Round 4" });
    expect(primary).toHaveClass("button--primary");
    fireEvent.click(screen.getByRole("button", { name: "Open Round 4" }));
    expect(await screen.findByText(/Round 4 opened/i)).toBeInTheDocument();
  });

  // TODO(scenario): map "Mission control opens the next round when only stranded tracks remain" after approval.
  it("opens the next round with the stranded tracks stated, pass inline", async () => {
    setUrl("?demo=1&state=stranded-round");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    // The header says the round is complete and the next one is ready.
    expect(screen.getByText("Round 2 complete · Round 3 is ready")).toBeInTheDocument();
    // A skipped turn is no longer a "needs someone" card.
    expect(screen.queryByText(/needs someone/)).not.toBeInTheDocument();
    // The next step is the next round, and it names what stays empty.
    expect(
      screen.getByText(/Aiko's track, Noor's track and Mateus' track will stay empty\./),
    ).toBeInTheDocument();
    const primary = screen.getByRole("button", { name: "Open Round 3" });
    expect(primary).toHaveClass("button--primary");
    // The pass sits inline next to the statement: it is never the only way.
    const pass = screen.getByRole("button", {
      name: /Pass .+ track unchanged/,
    });
    expect(pass).toHaveClass("button--secondary");
    expect(screen.getByText(/You cannot undo it\./)).toBeInTheDocument();
    fireEvent.click(pass);
    const confirm = await screen.findByRole("dialog", { name: /Pass .* unchanged\?/ });
    fireEvent.click(within(confirm).getByRole("button", { name: "Pass the track unchanged" }));
    expect(await screen.findByText(/Track passed unchanged/i)).toBeInTheDocument();
  });

  it("locks the roster from mission control", async () => {
    setUrl("?demo=1&state=lock-ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getAllByRole("button", { name: "Close Round 1" })[0]!);
    const dialog = await screen.findByRole("dialog", { name: "Close Round 1?" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Close Round 1" }));
    expect(await screen.findByText(/Round 1 closed\./i)).toBeInTheDocument();
  });

  // scenario: Mission control leads to the reveal after the last round
  it("reveals the event from mission control through the publish dialog", async () => {
    setUrl("?demo=1&state=reveal-ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Reveal event" }));
    // MSW-254: the mission route shows the same dialog and the same check as
    // the Reveal tab, not a shorter promise.
    const dialog = await screen.findByRole("dialog", {
      name: "Publish the reveal?",
    });
    expect(dialog).toHaveTextContent(
      "The bot publishes every title, name, credit, and comment in the reveal channel. This ends anonymity and cannot be undone.",
    );
    fireEvent.click(within(dialog).getByRole("button", { name: "Publish reveal" }));
    expect(await screen.findByText("Reveal published to the reveal channel.")).toBeInTheDocument();
  });

  // MSW-254: the mission route runs the same pending-turn check.
  it("gives the mission reveal the same pending-turn check", async () => {
    setUrl("?demo=1&state=default&dialog=reveal");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Publish the reveal?",
    });
    expect(within(dialog).getByText(/turns? still needs? a decision/i)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Publish reveal" })).toBeDisabled();
    fireEvent.click(within(dialog).getByRole("button", { name: "Review the turns" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await screen.findByRole("heading", { name: "Turns to resolve" })).toBeInTheDocument();
  });

  // R10 #3: the shared publish dialog blocks a reveal with no tracks, even
  // when the link opens it directly.
  // scenario: The publish dialog blocks a reveal with no tracks
  // scenario: The reveal link opens nothing before the event is active
  it("keeps Publish off in the reveal link before the event has tracks", async () => {
    setUrl("?demo=1&state=join-empty&view=mission&dialog=reveal");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(screen.queryByRole("dialog", { name: "Publish the reveal?" })).toBeNull();
  });

  // R10 #3: the shared stop dialog opens nothing before the queue starts.
  // scenario: The stop dialog opens nothing before the queue starts
  it("opens no stop dialog from the link before the queue starts", async () => {
    setUrl("?demo=1&state=queue&view=mission&queueBeforeStart=1&dialog=stop-queue");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Autumn Queue" });
    expect(screen.queryByRole("dialog", { name: "Stop the queue?" })).toBeNull();
  });

  // R13: after a publish, Participants must load the revealed stage at once.
  // scenario: A publish closes the leave and remove actions on Participants
  it("refreshes Participants after a publish so leave and remove close", async () => {
    setUrl("?demo=1&state=reveal-ready&dialog=leave");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Reveal event" }));
    const publish = await screen.findByRole("dialog", { name: "Publish the reveal?" });
    fireEvent.click(within(publish).getByRole("button", { name: "Publish reveal" }));
    expect(await screen.findByText("Reveal published to the reveal channel.")).toBeInTheDocument();

    fireEvent.click(
      within(screen.getByRole("navigation", { name: "Event" })).getByRole("button", {
        name: "Participants",
      }),
    );
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    expect(screen.queryByRole("dialog", { name: /Mark .* as left/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    expect(screen.queryByRole("menuitem", { name: /Mark as left…/ })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: /Remove from the event…/ })).toBeNull();
  });

  it("gives the mission reveal the same untitled warning and inline naming", async () => {
    setUrl("?demo=1&state=reveal-ready&titles=missing&dialog=reveal");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Publish the reveal?",
    });
    expect(within(dialog).getByText(/4 tracks have no title/i)).toBeInTheDocument();
    // MSW-254: the fix lives in this dialog. It never asks for Show names.
    expect(dialog).not.toHaveTextContent(/Show names/i);
    fireEvent.click(within(dialog).getAllByRole("button", { name: "Name this track" })[0]!);
    const field = within(dialog).getByLabelText("Title for track 1");
    expect(field).toHaveFocus();
    fireEvent.change(field, { target: { value: "Low Tide" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save title" }));
    await waitFor(() =>
      expect(within(dialog).getByText(/3 tracks have no title/i)).toBeInTheDocument(),
    );
    // The host keeps the same dialog and can name the next track.
    expect(within(dialog).getAllByRole("button", { name: "Name this track" })).toHaveLength(3);
  });

  it("shows the same turn list when the mission publish is refused", async () => {
    setUrl("?demo=1&state=reveal-ready&blocked=1&dialog=reveal");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Publish the reveal?",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Publish reveal" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await screen.findByRole("heading", { name: "Turns to resolve" })).toBeInTheDocument();
  });

  it("names the reveal ZIP instead of a raw path", async () => {
    const dialog = await import("@tauri-apps/plugin-dialog");
    vi.mocked(dialog.save).mockResolvedValueOnce("/home/host/Downloads/monsquaz-reveal.zip");
    setUrl("?demo=1&view=reveal&stream=0&state=reveal-ready");
    render(<App />);
    await screen.findByRole("button", { name: "Export ZIP" });
    fireEvent.click(screen.getByRole("button", { name: "Export ZIP" }));
    const toast = await screen.findByText("Reveal ZIP saved as monsquaz-reveal.zip in Downloads.");
    expect(toast).not.toHaveTextContent("/home/host");
  });

  it("shows the gateway failure in settings", async () => {
    setUrl("?demo=1&state=offline&view=settings");
    render(<App />);
    expect(await screen.findByText(/Discord rejected the bot key/i)).toBeInTheDocument();
    expect(screen.getAllByText("Key rejected").length).toBeGreaterThan(0);
  });

  it("reviews an extension decision", async () => {
    setUrl("?demo=1&state=default");
    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", {
        name: /^(Open|Needs your decision): Priya asked for 6 more hours/,
      }),
    );
    fireEvent.click(await screen.findByRole("button", { name: "Approve 6 hours" }));
    expect(await screen.findByText(/this changes nothing here/i)).toBeInTheDocument();
    // MSW-277: the debug line is gone from every shipped path.
    expect(screen.queryByText(/is applied to this decision/i)).toBeNull();
  });

  it("confirms a missed turn before it changes seen state", async () => {
    setUrl("?demo=1&state=default");
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Mark missed" }));
    const confirm = await screen.findByRole("dialog", {
      name: "Mark the turn missed?",
    });
    expect(document.activeElement).toHaveTextContent("Keep waiting");
    expect(confirm).not.toHaveTextContent(/pair|seen/i);
    // The confirmation names the person and the irreversible consequence.
    expect(confirm).toHaveTextContent(/Hana never gets this track again;/);
    expect(confirm).toHaveTextContent(/becomes an empty spot/);
    expect(confirm).toHaveTextContent("This cannot be undone.");
    fireEvent.click(within(confirm).getByRole("button", { name: "Keep waiting" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Mark missed" }));
    fireEvent.click(
      within(await screen.findByRole("dialog", { name: "Mark the turn missed?" })).getByRole(
        "button",
        { name: "Mark missed" },
      ),
    );
    expect(await screen.findByText(/this changes nothing here/i)).toBeInTheDocument();
  });

  it("opens the missed confirmation in the design state", async () => {
    setUrl("?demo=1&dialog=missed");
    render(<App />);
    const confirm = await screen.findByRole("dialog", {
      name: "Mark the turn missed?",
    });
    expect(confirm).toHaveTextContent("Hana never gets this track again");
    expect(confirm).toHaveTextContent("This cannot be undone.");
    expect(document.activeElement).toHaveTextContent("Keep waiting");
  });

  // scenario: The reveal opens stream-safe
  it("starts stream-safe and confirms before showing names", async () => {
    setUrl("?demo=1&view=reveal");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    const toggle = screen.getByRole("button", { name: /Show names|Hide names/ });
    expect(toggle).toHaveTextContent("Show names");
    expect(screen.getByText(/Seeded by Seed owner/)).toBeInTheDocument();
    expect(screen.queryByText("Zeynep")).not.toBeInTheDocument();
    // The host tools name no one, so they stay while names are hidden.
    expect(screen.getByText("Host tools")).toBeInTheDocument();
    expect(screen.getByLabelText("Track title")).toBeInTheDocument();
    const author = screen.getByLabelText("Author");
    expect(within(author).queryByRole("option", { name: "Zeynep" })).toBeNull();
    expect(within(author).getByRole("option", { name: "Host (you)" })).toBeInTheDocument();
    fireEvent.click(toggle);
    const dialog = await screen.findByRole("dialog", {
      name: "Show names on screen?",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Show names" }));
    expect(screen.getByText(/Seeded by Zeynep/)).toBeInTheDocument();
    expect(screen.getByText("Host tools")).toBeInTheDocument();
    expect(toggle).toHaveTextContent("Hide names");
    fireEvent.click(toggle);
    expect(screen.getByText(/Seeded by Seed owner/)).toBeInTheDocument();
    expect(toggle).toHaveTextContent("Show names");
  });

  it("attributes the host's own note to the host", async () => {
    setUrl("?demo=1&view=reveal&stream=0");
    render(<App />);
    await screen.findByText("Host tools");
    fireEvent.change(screen.getByLabelText("Author"), {
      target: { value: "host" },
    });
    fireEvent.change(screen.getByLabelText("Comment or answer"), {
      target: { value: "Thank you for a generous night." },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add comment" }));
    await waitFor(() => expect(screen.getByLabelText("Comment or answer")).toHaveValue(""));
    expect(screen.getByText("Thank you for a generous night.")).toBeInTheDocument();
    expect(screen.getByText("Host")).toBeInTheDocument();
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
    // The durable result is the heading. The confirmation is a toast that
    // expires after 5 s, so asserting it here failed whenever CI was slow
    // enough for the save to outlive it.
    expect(
      await screen.findByRole("heading", { level: 2, name: "New Name" }, { timeout: 20_000 }),
    ).toBeInTheDocument();
  });

  it("clears the saved-title toast when the host opens setup", async () => {
    setUrl("?demo=1&view=reveal&stream=0");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    fireEvent.change(screen.getByLabelText("Track title"), {
      target: { value: "New Name" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save title" }));
    // Wait for the durable result first: the toast is set in the same handler,
    // and waiting on the toast alone races the save under a loaded suite.
    // The row carries the new title once the save lands; the input value alone
    // is set by the change event and proves nothing.
    await screen.findAllByText("New Name", {}, { timeout: 20_000 });
    expect(
      await screen.findByText("Track title saved.", {}, { timeout: 20_000 }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Setup" }));
    await waitFor(() => expect(screen.queryByText("Track title saved.")).toBeNull());
  });

  it("redacts a comment before the reveal", async () => {
    setUrl("?demo=1&state=reveal-ready&view=reveal&stream=0");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    // D-113: the album names the seed owner, never the code.
    fireEvent.click(screen.getByRole("button", { name: /Midnight Draft/ }));
    const text = "The bassline answer in the second half is the best thing I heard all week.";
    expect(await screen.findByText(text)).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole("button", { name: /Redact .* comment/ })[0]);
    const dialog = await screen.findByRole("dialog", {
      name: "Redact this comment?",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Redact comment" }));
    expect(
      await screen.findByText("Comment redacted. It will not appear in the reveal."),
    ).toBeInTheDocument();
    expect(screen.queryByText(text)).not.toBeInTheDocument();
  });

  it("publishes the reveal from the presenter", async () => {
    setUrl("?demo=1&state=reveal-ready&view=reveal&stream=0");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    fireEvent.click(screen.getByRole("button", { name: "Publish reveal" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Publish the reveal?",
    });
    // The host reads the channel post before the irreversible click.
    expect(dialog).toHaveTextContent("What the bot posts");
    expect(dialog).toHaveTextContent("Ninth Order");
    expect(dialog).toHaveTextContent("Started by Zeynep");
    fireEvent.click(within(dialog).getByRole("button", { name: "Publish reveal" }));
    expect(await screen.findByText("Reveal published to the reveal channel.")).toBeInTheDocument();
    expect(screen.getByText("Published")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Publish reveal" })).not.toBeInTheDocument();
    // A published reveal shows the published names by default.
    expect(await screen.findByRole("button", { name: "Hide names" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Hide names" }));
    expect(screen.getByText(/names are hidden on this screen only/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Show names" }));
    const off = await screen.findByRole("dialog", {
      name: "Show names on screen?",
    });
    expect(within(off).getByText(/published reveal/i)).toBeInTheDocument();
    fireEvent.click(within(off).getByRole("button", { name: "Show names" }));
    expect(
      screen.getByText(/The reveal is published\. Names, titles, credits, and comments are public/),
    ).toBeInTheDocument();
  });

  it("keeps the reveal post masked in stream-safe mode", async () => {
    setUrl("?demo=1&state=reveal-ready&view=reveal&dialog=publish");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Publish the reveal?",
    });
    expect(dialog).toHaveTextContent("What the bot posts");
    expect(dialog).toHaveTextContent("It stays hidden while names are hidden.");
    expect(dialog).not.toHaveTextContent("Zeynep");
    expect(dialog).not.toHaveTextContent("Ninth Order");
  });

  it("gives every reveal blocker its own fix action", async () => {
    // The dense demo event is in Round 6 with open turns: no reveal yet.
    setUrl("?demo=1&view=reveal&stream=0&state=dense");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    const publish = screen.getByRole("button", { name: "Publish reveal" });
    expect(publish).toBeDisabled();
    const reason = document.getElementById(publish.getAttribute("aria-describedby") ?? "");
    expect(reason).toHaveTextContent(/Round 6, \S+'s track: no final file from/);
    expect(reason).toHaveTextContent(/have not opened yet\./);
    // Every turn blocker carries its own action.
    const fixes = within(reason!).getAllByRole("button", {
      name: "Fix this turn",
    });
    expect(fixes.length).toBe(within(reason!).getAllByText(/no final file from/).length);
    // The unopened-round blocker keeps its own, separate action.
    expect(
      within(reason!).getByRole("button", { name: "Go to mission control" }),
    ).toBeInTheDocument();
    // The blocker leads to mission control.
    fireEvent.click(fixes[0]!);
    expect(await screen.findByRole("region", { name: "Rounds" })).toBeInTheDocument();
  });

  // scenario: A queue reveal is blocked while the queue still has turns
  it("keeps Publish off in a running queue and names the tracks still out", async () => {
    setUrl("?demo=1&view=reveal&state=queue&stream=0");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    await screen.findByRole("button", { name: "Publish reveal" });
    const publish = screen.getByRole("button", { name: "Publish reveal" });
    expect(publish).toBeDisabled();
    const gate = await screen.findByText(
      /Preview\. The queue is still running\. \d+ tracks are still out; the list below names each one\. Publish opens when the queue is done, or when you stop it\./,
    );
    expect(gate).toBeInTheDocument();
    // The blocker card names the tracks, not only their count.
    expect(screen.getByRole("heading", { name: "Tracks to resolve" })).toBeInTheDocument();
    const blockers = document.getElementById("publish-blockers")!;
    expect(blockers).toHaveTextContent(/Aiko's track still needs a turn\./);
    expect(blockers).not.toHaveTextContent(/Round \d/);
  });

  it("does not print a build note in place of audio", async () => {
    setUrl("?demo=1&view=reveal");
    render(<App />);
    await screen.findByRole("heading", { name: "Reveal show" });
    expect(screen.queryByText(/preview build/)).toBeNull();
  });

  it("explains an infeasible plan in plain words without an empty matrix", async () => {
    setUrl("?demo=1&view=plan&state=infeasible");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    // The toast live regions are always present and empty; pick the filled one.
    const alert = screen
      .getAllByRole("alert")
      .find((node) => node.textContent?.includes("tracks to edit"));
    expect(alert).toHaveTextContent(/Raise the tracks to edit/);
    expect(document.body.textContent).not.toMatch(/host_generate_plan|handoffs|engine refused/i);
    expect(screen.queryByRole("table", { name: /assignment matrix/i })).not.toBeInTheDocument();
    expect(screen.getByText("No assignments yet")).toBeInTheDocument();
    // The primary fixes the cause named in the notice; Rebuild cannot.
    const fix = screen.getByRole("button", { name: "Open participants" });
    expect(fix).toHaveClass("button--primary");
    expect(screen.getByRole("button", { name: "Rebuild draft…" })).toHaveClass("button--secondary");
    fireEvent.click(fix);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    // The named person has the claim cap control.
    fireEvent.click(screen.getAllByRole("button", { name: /Actions for/ })[0]!);
    expect(screen.getByRole("menuitem", { name: "Change tracks to edit…" })).toBeInTheDocument();
  });

  it("does not make blocking away dates the primary action", async () => {
    setUrl("?demo=1&view=people&state=join-phase&dialog=away");
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: /Away dates for/ });
    // Full coverage: adding dates blocks the schedule, so it is not primary.
    expect(within(dialog).queryByRole("button", { name: "Add away range" })).toBeNull();
    const add = within(dialog).getByRole("button", { name: "Add away dates" });
    expect(add).not.toHaveClass("button--primary");
    expect(
      within(dialog).getByText(
        /Everyone edits every round in this event, so an away date that overlaps a round/,
      ),
    ).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Cancel" })).toBeInTheDocument();
    expect(dialog.textContent).not.toMatch(/database|UTC/);
    // An invalid range is announced and tied to both date fields.
    fireEvent.change(within(dialog).getByLabelText("Away until"), {
      target: { value: "2020-01-01T00:00" },
    });
    fireEvent.click(add);
    const error = await within(dialog).findByRole("alert");
    expect(error).toHaveTextContent("The end date must be later than the start date.");
    expect(within(dialog).getByLabelText("Away from").getAttribute("aria-describedby")).toContain(
      error.id,
    );
    expect(within(dialog).getByLabelText("Away until").getAttribute("aria-describedby")).toContain(
      error.id,
    );
  });

  it("roves focus over every interactive matrix cell, gaps included", async () => {
    setUrl("?demo=1&view=plan&state=flexible");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    const table = screen.getByRole("table", { name: /assignment matrix/i });
    const buttons = within(table).getAllByRole("button");
    // Every interactive cell joins the grid; exactly one is in the tab order.
    for (const button of buttons) {
      expect(button).toHaveAttribute("data-matrix-cell");
    }
    const tabbable = buttons.filter((button) => button.tabIndex === 0);
    expect(tabbable).toHaveLength(1);
    expect(tabbable[0]).toBe(buttons[0]);
    // Arrows move between the interactive cells. A gap is not one: it has no
    // assignment row to edit.
    let current = buttons[0]!;
    current.focus();
    for (let step = 0; step < 4; step += 1) {
      fireEvent.keyDown(current, { key: "ArrowRight" });
      current = document.activeElement as HTMLElement;
    }
    expect(current).toHaveAttribute("data-matrix-cell");
    expect(current).not.toHaveAccessibleName(/empty spot/);
    // The focused cell becomes the one tab stop.
    expect(current.tabIndex).toBe(0);
    expect(buttons[0]!.tabIndex).toBe(-1);
  });

  it("changes one assignment before the schedule is locked", async () => {
    setUrl("?demo=1&view=plan&state=flexible");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    const firstCell = screen.getAllByRole("button", {
      name: /Edit R02 /,
    })[0];
    firstCell.focus();
    fireEvent.keyDown(firstCell, { key: "ArrowRight" });
    expect(document.activeElement).toHaveAccessibleName(/Edit R03 /);
    fireEvent.click(firstCell);
    const dialog = await screen.findByRole("dialog", {
      name: "Change who edits in Round 2",
    });
    const select = await within(dialog).findByLabelText("New person");
    expect((select as HTMLSelectElement).value).toBe("");
    const save = within(dialog).getByRole("button", { name: "Save change" });
    expect(save).toBeDisabled();
    expect(document.getElementById(save.getAttribute("aria-describedby") ?? "")).toHaveTextContent(
      "Choose a person to save the change.",
    );
    const options = within(select).getAllByRole("option");
    expect(options.length).toBeGreaterThan(1);
    fireEvent.change(select, { target: { value: options[1].getAttribute("value") } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save change" }));
    expect(await screen.findByText("Schedule saved as a new version.")).toBeInTheDocument();
    expect(screen.getByText("Plan v2")).toBeInTheDocument();
    expect(
      screen.queryByRole("dialog", { name: "Change who edits in Round 2" }),
    ).not.toBeInTheDocument();
  });

  it("explains when no valid swap exists", async () => {
    setUrl("?demo=1&view=plan&state=flexible&dialog=edit&nocandidates=1");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Change who edits in Round 2",
    });
    expect(
      await within(dialog).findByText(/No person in this round can take this track/),
    ).toBeInTheDocument();
    const replace = await within(dialog).findByRole("button", {
      name: "Replace draft",
    });
    // The only action that can work is primary, not the Save that must fail.
    expect(replace).toHaveClass("button--primary");
    const save = within(dialog).getByRole("button", { name: "Save change" });
    expect(save).toBeDisabled();
    // The candidates load asynchronously, so the button settles into the
    // blocked variant a tick after the explanation appears.
    await waitFor(() => expect(save).toHaveClass("button--secondary"));
    expect(
      within(dialog).getByText(/Close this dialog to keep the person who edits it/),
    ).toBeInTheDocument();
  });

  it("keeps the matrix first and the locked plan warnings in plain words", async () => {
    setUrl("?demo=1&view=plan");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    const warnings = screen.getByRole("heading", {
      name: "Planner warnings",
    });
    const matrix = screen.getByRole("heading", { name: "Assignment matrix" });
    // The matrix is the object of the page; the warnings follow it, and the
    // header chip names them (visual review, cycle 5).
    expect(
      matrix.compareDocumentPosition(warnings) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    // The header carries the count next to Locked.
    expect(screen.getByText("1 warning · 1 note")).toBeInTheDocument();
    expect(screen.queryByText(/seen ledger/)).toBeNull();
    expect(screen.queryByText(/global pool/)).toBeNull();
    expect(screen.getByText("Phases 2–4 used tracks from every group")).toBeInTheDocument();
  });

  it("states that R01 shows the seeder and defines the cell marks", async () => {
    setUrl("?demo=1&view=plan");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    const legend = screen.getByRole("list", { name: "Matrix marks" });
    expect(legend).toHaveTextContent("R01 shows who seeded the track");
    expect(legend).not.toHaveTextContent(/Each cell shows who edits/);
    expect(legend).toHaveTextContent("An empty spot means that no person edits");
    expect(legend).toHaveTextContent(/shuffle mark/);
    // The R01 cell really is the seeder, as the legend says.
    const seeded = screen.getAllByTitle(/^Seeded by /)[0];
    const owner = seeded?.getAttribute("title")?.replace("Seeded by ", "");
    expect(owner).toBeTruthy();
    expect(seeded).toHaveTextContent(owner?.split(" ")[0] ?? "");
  });

  it("writes graph headings as prose and keeps R01 as a grid code", async () => {
    setUrl("?demo=1&view=plan");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    // The graph names the exchange round that is open now (visual review,
    // cycle 5): Round 3 in the demo, not the fixed first exchange round.
    expect(screen.getByRole("heading", { name: "Round 3 graph" })).toBeInTheDocument();
    expect(screen.queryByText("R03 graph")).toBeNull();
  });

  it("uses one label for the participants step at every width", async () => {
    setUrl("?demo=1&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    expect(screen.queryByText("People", { selector: ".nav-item__label--short" })).toBeNull();
    expect(screen.getByRole("button", { name: "Participants" })).toBeInTheDocument();
  });

  it("names the event rail as sections, without numbers", async () => {
    setUrl("?demo=1&view=mission");
    render(<App />);
    const rail = await screen.findByRole("navigation", { name: "Event" });
    // The header states the round; the rail never counts its own steps.
    expect(rail.querySelector(".nav-item__index")).toBeNull();
    for (const label of ["Setup", "Participants", "Schedule", "Reveal"]) {
      expect(within(rail).getByRole("button", { name: label })).toBeInTheDocument();
    }
    // The round lives in the header pill, not in the rail.
    expect(
      await screen.findByText("Round 3", { selector: ".nav-item__detail" }),
    ).toBeInTheDocument();
  });

  // scenario: The join phase closes joining from its primary action
  it("copies the join instructions during the join phase", async () => {
    setUrl("?demo=1&state=join-phase&view=mission");
    render(<App />);
    expect(await screen.findByRole("heading", { name: "Invite participants" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Copy join instructions" }));
    expect(await screen.findByText("Join instructions copied.")).toBeInTheDocument();
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(expect.stringContaining(".mptm"));
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(expect.stringContaining("20 MB"));
    expect(navigator.clipboard.writeText).toHaveBeenCalledWith(
      expect.stringContaining("3. Make one track from the starter pack"),
    );
    // A disclosure shows the exact text behind the copy action.
    const preview = screen.getByText("Preview the message").closest("details")!;
    expect(preview).not.toHaveAttribute("open");
    fireEvent.click(within(preview).getByText("Preview the message"));
    expect(preview).toHaveAttribute("open");
    const copied = (
      navigator.clipboard.writeText as unknown as {
        mock: { calls: string[][] };
      }
    ).mock.calls[0]![0];
    await waitFor(() => expect(preview.querySelector("pre")!.textContent).toBe(copied));
  });
  // scenario: The join card stays open after the seed deadline until the host closes joining

  it("keeps the join card open after the seed deadline until the host closes joining", async () => {
    setUrl("?demo=1&state=join-closed&view=mission");
    render(<App />);
    const heading = await screen.findByRole("heading", {
      name: "Invite participants",
    });
    const card = heading.closest("section")!;
    // The engine takes a join until the host closes joining (R1 #1).
    expect(card.textContent).not.toMatch(/Nobody can join|intake is closed/i);
    expect(card.textContent).toContain("People can still join until you close Round 1.");
    expect(card.textContent).toContain("/swap join");
    expect(document.querySelector(".seed-round-card")?.textContent).toContain("Deadline passed");
    // The deadline passed, so the top card carries the close as its one primary.
    expect(screen.getByRole("button", { name: "Close Round 1" })).toHaveClass("button--primary");
  });
  it("offers the join in every join-phase state", async () => {
    for (const state of ["join-closed", "join-seeded", "join-late", "join-empty", "join-offline"]) {
      setUrl(`?demo=1&state=${state}&view=mission`);
      const { unmount } = render(<App />);
      await screen.findByRole("heading", {
        level: 1,
        name: "Night Shift Vol. 2",
      });
      const text = document.body.textContent ?? "";
      // The engine takes a join until the host closes joining, so every
      // join-phase card keeps the copy action. The steps and the command
      // print only while a seed is still missing.
      expect(text, state).toContain("Copy join instructions");
      if (state !== "join-seeded" && state !== "join-late") {
        expect(text, state).toContain("Run this in the server");
      }
      unmount();
    }
  });
  // scenario: The join card closes when every seed is in

  it("says when no seed has arrived and when every seed is in", async () => {
    setUrl("?demo=1&state=join-empty&view=mission");
    const { unmount } = render(<App />);
    let card = (await screen.findByRole("heading", { name: "Invite participants" })).closest(
      "section",
    )!;
    expect(card.textContent).toContain("Run this in the server");
    expect(document.querySelector(".seed-round-card")?.textContent).toContain("Open");
    expect(screen.getByText(/0 of 12 participants/)).toBeInTheDocument();
    unmount();

    setUrl("?demo=1&state=join-seeded&view=mission");
    render(<App />);
    card = (await screen.findByRole("heading", { name: "Invite participants" })).closest(
      "section",
    )!;
    expect(card.textContent).toContain(
      "Every expected seed is in. Joining stays open until you close it.",
    );
    expect(card.textContent).not.toContain("Joining is open");
    // Joining still accepts one more person, so the card still offers the
    // command and the copy action.
    expect(within(card).getByRole("button", { name: "Copy join instructions" })).toBeVisible();
  });

  // scenario: The outage card offers no join post after joining closed
  it("puts the welcome-back card first with the re-join list and its message", async () => {
    setUrl("?demo=1&state=outage&view=mission");
    render(<App />);
    const card = await screen.findByRole("region", {
      name: "The bot was offline for 3 hours",
    });
    // R3 #4: joining closed long ago, so the card offers no rejoin post and
    // names no join window; it gives the time back.
    expect(within(card).queryByText(/Outage window for \/swap join/)).toBeNull();
    expect(card.textContent).not.toMatch(/swap join/);
    expect(within(card).getByRole("button", { name: "Extend 3 hours" })).toBeInTheDocument();
    expect(
      within(card).queryByRole("button", { name: "Post in the announcement channel" }),
    ).toBeNull();
  });
  // scenario: The join phase closes joining from its primary action

  it("invites first and closes joining after one confirmation", async () => {
    setUrl("?demo=1&state=join-phase&view=mission");
    render(<App />);
    // While people still need a seed, the action a host needs is the invite.
    const card = (await screen.findByRole("heading", { name: "Invite participants" })).closest(
      "section",
    )!;
    // The top card owns the one primary; the invite card keeps the printed
    // steps and the copy action.
    const post = screen.getByRole("button", { name: "Post the join message" });
    expect(post).toHaveClass("button--primary");
    expect(document.querySelectorAll(".button--primary")).toHaveLength(1);
    // Closing early stays possible, as a deliberate step beside the card.
    const close = screen.getByRole("button", { name: "Close Round 1" });
    expect(close).toHaveClass("button--secondary");
    // The instructions print while joining is open.
    expect(card.textContent).toContain("Run this in the server");
    fireEvent.click(close);
    const dialog = await screen.findByRole("dialog", {
      name: "Close Round 1?",
    });
    expect(within(dialog).getByText(/New people cannot join after this/)).toBeInTheDocument();
  });
  // scenario: The irreversible late-seed choice is not the default

  it("names one close action for the join phase", async () => {
    for (const state of ["join-phase", "join-closed", "join-seeded"]) {
      setUrl(`?demo=1&state=${state}&view=mission`);
      const { unmount } = render(<App />);
      await screen.findByRole("heading", { name: "Invite participants" });
      const text = document.body.textContent ?? "";
      expect(text, state).not.toMatch(
        /Lock the roster|Close seed round and lock the roster|Close seed intake and lock the roster/,
      );
      expect(text, state).not.toMatch(/close the round when you are ready/i);
      unmount();
    }
  });

  it("puts the one primary action in the next step", async () => {
    setUrl("?demo=1&state=join-late&view=mission");
    const late = render(<App />);
    const next = await screen.findByRole("region", { name: "Hana sent a late seed" });
    // The irreversible choice never reads as the default (MSW-236).
    expect(within(next).getByRole("button", { name: "Accept seed" })).toHaveClass(
      "button--primary",
    );
    expect(within(next).getByRole("button", { name: "Decline" })).toHaveClass("button--secondary");
    expect(document.body.textContent).not.toMatch(/Nothing needs you/);
    late.unmount();

    setUrl("?demo=1&state=seed-setup&view=mission");
    render(<App />);
    // D-117: the pack is optional, so the upload is a secondary control and
    // the next step is Round 1.
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(screen.queryByRole("button", { name: /Upload the starter pack/ })).toBeNull();
    expect(screen.getByRole("button", { name: "Upload a starter pack…" })).toHaveClass(
      "button--secondary",
    );
  });

  it("shows the copy fallback when the clipboard fails", async () => {
    setUrl("?demo=1&state=join-phase&view=mission");
    const writeText = vi
      .mocked(navigator.clipboard.writeText)
      .mockRejectedValueOnce(new Error("blocked"));
    render(<App />);
    await screen.findByRole("heading", { name: "Invite participants" });
    fireEvent.click(screen.getByRole("button", { name: "Copy join instructions" }));
    expect(
      await screen.findByText("Could not copy. Select the text below and copy it."),
    ).toBeInTheDocument();
    expect(writeText).toHaveBeenCalled();
    expect(
      within(document.querySelector(".join-fallback")!).getByText(
        /1\. Run \/swap join in the server\./,
      ),
    ).toBeInTheDocument();
  });

  it("prints the join steps while joining is open", async () => {
    setUrl("?demo=1&state=join-phase&view=mission");
    render(<App />);
    const heading = await screen.findByRole("heading", {
      name: "Invite participants",
    });
    const card = heading.closest("section")!;
    expect(card.textContent).not.toMatch(/\{[a-z]+\}/);
    expect(card.textContent).toContain("Run this in the server:");
    // R1 #19: the participant text sits in one labelled quote box.
    expect(card.textContent).not.toContain("needs no numbers");
    expect(within(card).getByLabelText("Copy this to your server").tagName).toBe("BLOCKQUOTE");
    expect(card.textContent).toMatch(
      /The bot then sends your starter pack and tells you how many tracks you can edit/,
    );
    expect(within(card).getByRole("button", { name: "Copy join instructions" })).toHaveClass(
      "button--secondary",
    );
  });

  // TODO(scenario): map "The late seed appears only when one waits" after
  // approval.
  it("claims no late seed when none waits", async () => {
    setUrl("?demo=1&state=join-closed&view=mission");
    render(<App />);
    const heading = await screen.findByRole("heading", {
      name: "Invite participants",
    });
    const page = heading.closest(".view")!;
    expect(page.textContent).not.toMatch(/late seed/i);
  });

  // TODO(scenario): map "The bot card and the pill agree" after approval.
  it("shows one bot state on the pill and the mission card", async () => {
    setUrl("?demo=1&state=join-offline&view=mission");
    render(<App />);
    const card = await screen.findByRole("heading", {
      name: "The bot is reconnecting",
    });
    expect(card).toBeInTheDocument();
    const pill = document.querySelector<HTMLElement>(".topbar .status-chip")!;
    expect(pill).toHaveAttribute("data-bot-state", "reconnecting");
    expect(pill).toHaveTextContent("Bot reconnecting");
    expect(pill).not.toHaveTextContent("Bot ok");
  });

  it("flips the pill and the bot card when the poll reads a dead bot", async () => {
    setUrl("?demo=1&view=mission");
    // Hold the 30 s poll so the test can run it once, on demand.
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
    try {
      render(<App />);
      await screen.findByRole("heading", {
        level: 1,
        name: "Night Shift Vol. 2",
      });
      const pill = document.querySelector<HTMLElement>(".topbar .status-chip")!;
      expect(pill).toHaveTextContent("Bot ok");
      const dead = await demoMissionControl("default");
      dead.bot = {
        status: "Offline",
        label: "Monsquaz Bot",
        detail: "Discord did not answer.",
        lastSeen: null,
      };
      vi.mocked(loadMissionControl).mockResolvedValueOnce(dead);
      expect(polls.length).toBeGreaterThan(0);
      await act(async () => {
        for (const poll of polls) {
          poll();
        }
        await Promise.resolve();
      });
      await waitFor(() => expect(pill).toHaveTextContent("Bot offline"));
      expect(screen.getByRole("heading", { name: "The bot is offline" })).toBeInTheDocument();
    } finally {
      spy.mockRestore();
    }
  });

  it("shows the join instructions in the setup review", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup&step=review");
    render(<App />);
    expect(await screen.findByRole("heading", { name: "Invite participants" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Copy join instructions" })).toBeDisabled();
    expect(screen.getByText("Draft preview")).toBeInTheDocument();
    expect(screen.getByText("Run this in the server:")).toBeInTheDocument();
  });

  it("keeps the round Extend beside an open deadline card", async () => {
    setUrl("?demo=1&view=mission");
    const { unmount } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const rounds = screen.getByRole("region", { name: "Rounds" });
    expect(within(rounds).getByRole("button", { name: "Extend deadline" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Extend 6 hours" })).toBeInTheDocument();
    unmount();
    // An open round with no card keeps the control too.
    setUrl("?demo=1&view=mission&state=dense");
    render(<App />);
    await screen.findByRole("heading", { level: 1 });
    expect(
      within(screen.getByRole("region", { name: "Rounds" })).getByRole("button", {
        name: "Extend deadline",
      }),
    ).toBeInTheDocument();
  });

  it("opens Round 1 without a pack and ties the seed deadline error to its field", async () => {
    setUrl("?demo=1&view=mission&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    // D-117: a pack is optional, so Round 1 never waits for an upload.
    const open = screen.getByRole("button", { name: "Open Round 1" });
    expect(open).toBeEnabled();
    // The help does not repeat the date the field shows.
    expect(screen.queryByText(/The seed round closes at/)).toBeNull();
    const field = screen.getByLabelText("Round 1 deadline");
    expect(field).not.toHaveAttribute("aria-invalid");
    fireEvent.change(field, { target: { value: "2000-01-01T10:00" } });
    expect(field).toHaveAttribute("aria-invalid", "true");
    const error = screen.getByText("Choose a Round 1 deadline from now up to 1 year ahead.");
    expect(field.getAttribute("aria-describedby")).toContain(error.id);
  });

  it("shows a passed seed deadline as passed, with the one action that fixes it", async () => {
    setUrl("?demo=1&state=seed-setup&view=mission&seedPast=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });

    expect(screen.queryByLabelText("Round 1 deadline")).toBeNull();
    expect(screen.getByText("Round 1 deadline passed")).toBeInTheDocument();
    const choose = screen.getByRole("button", {
      name: "Choose a new deadline",
    });
    fireEvent.click(choose);
    const field = await screen.findByLabelText("Round 1 deadline");
    expect(zonedEpoch((field as HTMLInputElement).value, "Europe/Stockholm")).toBeGreaterThan(
      nowSecs(),
    );
    expect(screen.getByRole("button", { name: "Open Round 1" })).toBeInTheDocument();
  });

  it("never renders a default seed deadline in the past", async () => {
    setUrl("?demo=1&state=seed-setup&view=mission");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const field = screen.getByLabelText("Round 1 deadline");
    expect(zonedEpoch((field as HTMLInputElement).value, "Europe/Stockholm")).toBeGreaterThan(
      nowSecs(),
    );
  });

  it("ties the claim reminder and round deadline errors to their fields", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup&mode=Queue");
    const { unmount } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const reminder = screen.getByLabelText("Claim reminder");
    expect(reminder).not.toHaveAttribute("aria-invalid");
    fireEvent.change(reminder, { target: { value: "custom" } });
    const custom = screen.getByLabelText("Custom claim reminder hours");
    fireEvent.change(custom, { target: { value: "999" } });
    const error = document.getElementById("queue-claim-reminder-error")!;
    expect(error).toHaveTextContent(/The claim reminder must be before the end/);
    expect(reminder.getAttribute("aria-describedby")).toContain(error.id);
    expect(custom).toHaveAttribute("aria-invalid", "true");
    expect(custom.getAttribute("aria-describedby")).toContain(error.id);
    unmount();

    setUrl("?demo=1&view=mission&state=dense");
    render(<App />);
    await screen.findByRole("heading", { level: 1 });
    fireEvent.click(
      within(screen.getByRole("region", { name: "Rounds" })).getByRole("button", {
        name: "Extend deadline",
      }),
    );
    const field = await screen.findByLabelText("New deadline");
    expect(field).not.toHaveAttribute("aria-invalid");
    fireEvent.change(field, { target: { value: "2000-01-01T10:00" } });
    expect(field).toHaveAttribute("aria-invalid", "true");
    expect(field.getAttribute("aria-describedby")).toContain("move-round-deadline-error");
    expect(document.getElementById("move-round-deadline-error")).toBeInTheDocument();
  });

  it("locks the roster through one dialog in the Join phase", async () => {
    setUrl("?demo=1&view=mission&state=lock-ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const lock = screen.getAllByRole("button", { name: "Close Round 1" })[0]!;
    fireEvent.click(lock);
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("button", { name: "Close Round 1" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "Lock the roster?" })).toBeNull();
  });

  it("keeps the upload step first when no bot is set up and no computer runs one", async () => {
    // A clean first launch: no token, so no computer runs the bot. That is
    // not news; the next step stays the starter pack upload.
    setUrl("?demo=1&view=mission&state=seed-setup&bot=0&backup=no-lock");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(
      await screen.findByRole("button", { name: "Upload a starter pack…" }),
    ).toBeInTheDocument();
    expect(screen.queryByText("The bot is not running")).toBeNull();
  });

  it("keeps the view title on an error state", async () => {
    setUrl("?demo=1&view=people&state=error");
    render(<App />);
    expect(
      await screen.findByRole("heading", { level: 1, name: "Participants" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("heading", {
        level: 2,
        name: "Participants could not load",
      }),
    ).toBeInTheDocument();
    // One load failure sentence, not three.
    expect(screen.queryByText("Couldn't start")).not.toBeInTheDocument();
    expect(screen.queryByText("This page could not load.")).not.toBeInTheDocument();
    expect(screen.queryByText("The app could not load your event data.")).not.toBeInTheDocument();
  });
  // scenario: A new install shows the first-run guidance

  it("shows the first-run state", async () => {
    setUrl("?demo=1&state=empty");
    render(<App />);
    expect(
      await screen.findByRole("heading", {
        level: 1,
        name: /set up monsquaz swap/i,
      }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Connect the bot" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Connect the bot" }));
    expect(
      await screen.findByRole("heading", { name: "Connect the Discord bot" }),
    ).toBeInTheDocument();
  });
  // scenario: An event screen in a new install shows the create path

  it("never shows an error for an event screen without an event", async () => {
    setUrl("?demo=1&view=mission&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Set up Monsquaz Swap" });
    const steps = [
      { label: "Participants", heading: "Participants" },
      { label: "Schedule", heading: "Schedule planner" },
      { label: "Reveal", heading: "Reveal show" },
      { label: "Setup", heading: "Event setup" },
    ];
    for (const step of steps) {
      fireEvent.click(screen.getByRole("button", { name: step.label }));
      expect(
        await screen.findByRole("heading", { level: 1, name: step.heading }),
      ).toBeInTheDocument();
      expectNoErrorState();
      if (step.heading === "Event setup") {
        // Setup is the create path: the first-run wizard is on screen.
        expect(await screen.findByLabelText("Event name")).toBeInTheDocument();
        continue;
      }
      expect(
        screen.getByText("Create an event first. This screen opens after you create one."),
      ).toBeVisible();
      fireEvent.click(screen.getByRole("button", { name: "Open event setup" }));
      expect(
        await screen.findByRole("heading", { level: 1, name: "Event setup" }),
      ).toBeInTheDocument();
    }
  });

  it("never shows an error from a palette destination without an event", async () => {
    setUrl("?demo=1&view=mission&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Set up Monsquaz Swap" });
    const targets = [
      { command: "Go to mission control", heading: "Set up Monsquaz Swap" },
      { command: "Go to event setup", heading: "Event setup" },
      { command: "Go to participants", heading: "Participants" },
      { command: "Go to schedule planner", heading: "Schedule planner" },
      { command: "Go to reveal show", heading: "Reveal show" },
      { command: "Go to audit log", heading: "Audit log" },
      { command: "Go to settings", heading: "Settings" },
    ];
    for (const target of targets) {
      fireEvent.click(screen.getByRole("button", { name: /Jump to/ }));
      const command = await screen.findByRole("option", {
        name: new RegExp(target.command),
      });
      fireEvent.click(command);
      expect(
        await screen.findByRole("heading", { level: 1, name: target.heading }),
      ).toBeInTheDocument();
      expectNoErrorState();
      const eventScreen = ["Participants", "Schedule planner", "Reveal show", "Audit log"];
      if (eventScreen.includes(target.heading)) {
        fireEvent.click(screen.getByRole("button", { name: "Open event setup" }));
        expect(
          await screen.findByRole("heading", { level: 1, name: "Event setup" }),
        ).toBeInTheDocument();
      }
    }
  });

  it("keeps every event step working with an event in each phase", async () => {
    const phases = [
      "seed-setup",
      "join-phase",
      "not-started",
      "default",
      "reveal-ready",
      "published",
    ];
    for (const phase of phases) {
      setUrl(`?demo=1&view=mission&state=${phase}`);
      const { unmount } = render(<App />);
      await screen.findByRole("heading", { level: 1 });
      for (const [label, heading] of [
        ["Participants", "Participants"],
        ["Schedule", "Schedule planner"],
        ["Reveal", "Reveal show"],
      ]) {
        fireEvent.click(screen.getByRole("button", { name: label }));
        expect(await screen.findByRole("heading", { level: 1, name: heading })).toBeInTheDocument();
        expectNoErrorState();
      }
      unmount();
    }
  });

  // scenario: The host sees why Continue is not available without an event name
  it("does not show sample data as the event name on the first run", async () => {
    setUrl("?demo=1&state=empty&view=setup");
    render(<App />);
    const name = await screen.findByLabelText("Event name");
    expect(name).toHaveValue("");
    expect(name).not.toHaveAttribute("placeholder", "Night Shift Vol. 2");
    const next = screen.getByRole("button", { name: "Review settings" });
    expect(next).toBeDisabled();
    expect(next).toHaveAccessibleDescription("Add an event name to continue.");
    expect(screen.getByText("Add an event name to continue.")).toBeVisible();
    fireEvent.change(name, { target: { value: "Winter Swap" } });
    expect(next).toBeEnabled();
    expect(screen.queryByText("Add an event name to continue.")).not.toBeInTheDocument();
  });

  it("opens a prefilled issue from the help menu", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Open help" }));
    fireEvent.click(screen.getByRole("button", { name: "Report a problem" }));
    await waitFor(() =>
      expect(vi.mocked(openUrl)).toHaveBeenCalledWith(
        expect.stringMatching(/^https:\/\/github\.com\/RAMPKORV\/monsquaz-swap\/issues\/new\?/),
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
    expect(screen.getByText(/^\d+ of \d+ entries$/)).toBeInTheDocument();
  });

  it("searches the whole audit log on the server", async () => {
    const actualAudit = vi.mocked(loadAuditLog).getMockImplementation()!;
    const entry = (id: string, action: string, subject: string): AuditEntry => ({
      id,
      at: "17 Nov, 08:00",
      atSeconds: 1_794_902_400,
      actor: "Host",
      action,
      subject,
      reason: "",
      changes: [],
      details: [],
      code: "A-0009",
    });
    const visible = entry("audit-9", "Event created", "Night Shift Vol. 2");
    const older = entry("audit-1", "Round opened", "Mira's track");
    vi.mocked(loadAuditLog).mockImplementation(async (_scenario, _before, query) =>
      query === "Mira"
        ? { entries: [older], hasMore: false, total: 1, nextBeforeId: null }
        : { entries: [visible], hasMore: true, total: 5000, nextBeforeId: 9 },
    );
    try {
      setUrl("?demo=1&view=audit");
      render(<App />);
      expect((await screen.findAllByText("Event created")).length).toBeGreaterThan(0);
      fireEvent.change(screen.getByLabelText("Search the audit log"), {
        target: { value: "Mira" },
      });
      await waitFor(() => expect(loadAuditLog).toHaveBeenLastCalledWith("default", null, "Mira"));
      expect((await screen.findAllByText("Round opened")).length).toBeGreaterThan(0);
      expect(screen.queryAllByText("Event created")).toHaveLength(0);
      expect(screen.getByText("1 of 1 entries")).toBeInTheDocument();
    } finally {
      vi.mocked(loadAuditLog).mockImplementation(actualAudit);
    }
  });

  it("prints no empty audit labels and shows the scroll cue", async () => {
    setUrl("?demo=1&view=audit");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Audit log" });
    // A label never prints without its value.
    expect(document.querySelectorAll(".cell-empty")).toHaveLength(0);
    expect(screen.getByText("Scroll the table for more entries.")).toBeInTheDocument();
  });

  it("does not offer local data deletion until the command exists", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", {
      level: 1,
      name: "Settings",
    });
    expect(screen.queryByRole("button", { name: "Delete event data" })).not.toBeInTheDocument();
    expect(screen.queryByText("Danger zone")).not.toBeInTheDocument();
  });

  it("switches between dark and light themes", async () => {
    const { container } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const app = container.querySelector(".app");
    expect(app).toHaveAttribute("data-theme", "dark");
    fireEvent.click(screen.getByRole("button", { name: "Switch to light theme" }));
    expect(app).toHaveAttribute("data-theme", "light");
    fireEvent.click(screen.getByRole("button", { name: "Switch to dark theme" }));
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
    expect(container.querySelector(".app")).toHaveAttribute("data-theme", "light");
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
    // D-117: no file retention field. Any settings change makes the form dirty.
    const zone = screen.getByLabelText("Default timezone") as HTMLSelectElement;
    const other = Array.from(zone.options).find((option) => option.value !== zone.value)!;
    fireEvent.change(zone, { target: { value: other.value } });
    expect(screen.queryByLabelText("Keep files for")).toBeNull();
    fireEvent.click(screen.getAllByRole("button", { name: "Save changes" })[0]);
    expect(await screen.findByText("Settings saved on this computer.")).toBeInTheDocument();
  });

  it("explains the empty server and channel rows before a bot key", async () => {
    setUrl("?demo=1&view=settings&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expect(screen.getByText("Connect the bot to choose a server.")).toBeInTheDocument();
    const channels = screen.getByRole("heading", { name: "Channels" }).closest("section")!;
    expect(
      within(channels).getByText(
        "The server and channels are available after you connect the bot.",
      ),
    ).toBeInTheDocument();
    expect(within(channels).queryByRole("button")).toBeNull();
  });

  it("opens the command palette with Ctrl K and navigates", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(screen.getByRole("dialog", { name: "Command palette" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("option", { name: /go to audit log/i }));
    expect(await screen.findByRole("heading", { level: 1, name: "Audit log" })).toBeInTheDocument();
  });

  it("offers Connect the bot before a bot exists and the test after", async () => {
    setUrl("?demo=1&view=mission&state=empty&readiness=blocked&palette=1");
    const { unmount } = render(<App />);
    await screen.findByRole("heading", {
      level: 1,
      name: "Set up Monsquaz Swap",
    });
    const first = await screen.findByRole("dialog", { name: "Command palette" });
    expect(within(first).getByRole("option", { name: /connect the bot/i })).toBeInTheDocument();
    expect(within(first).queryByRole("option", { name: /test the bot connection/i })).toBeNull();
    unmount();

    setUrl("?demo=1&view=mission&palette=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const second = await screen.findByRole("dialog", {
      name: "Command palette",
    });
    expect(within(second).queryByRole("option", { name: /connect the bot/i })).toBeNull();
    expect(
      within(second).getByRole("option", { name: /open connection settings/i }),
    ).toBeInTheDocument();
  });

  it("saves the current event and never creates a second one", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.queryByRole("button", { name: "Create event" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    expect(await screen.findByText("Settings saved.")).toBeInTheDocument();
    expect(screen.queryByText(/Preview: Night Shift Vol. 2 is ready/i)).not.toBeInTheDocument();
  });

  it("names the event under edit and offers no second event without a library", async () => {
    setUrl("?demo=1&view=setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.getByText(/You are editing/)).toHaveTextContent(
      "You are editing Night Shift Vol. 2",
    );
    // D-096 has no event library, so a second event would replace the current
    // one in the only pointer the app keeps.
    expect(screen.queryByRole("button", { name: "Start another event" })).toBeNull();
  });

  it("locks most settings and keeps the round length editable", async () => {
    setUrl("?demo=1&view=setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.getByText(/Settings locked /)).toBeInTheDocument();
    // D-122: the same page as create; locked fields are read-only.
    expect(screen.getByRole("heading", { name: "Event settings" })).toBeInTheDocument();
    expect(screen.getByLabelText("Event name")).toBeDisabled();
    expect(screen.getByLabelText("Participation")).toBeDisabled();
    expect(screen.getByLabelText("Round window")).toBeEnabled();
    expect(screen.getByLabelText("More time")).toBeEnabled();
    expect(screen.queryByLabelText("Quiet hours start")).toBeNull();
    expect(screen.queryByLabelText("Exchange rounds (R2..RN)")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Create event" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Save changes" })).toBeInTheDocument();
  });

  it("shows the stored values of a locked event, not an unsaved draft", async () => {
    const saved = await demoSetup("default");
    window.sessionStorage.setItem(
      `msw.setup.draft.${saved.event?.id}`,
      JSON.stringify({ roundWindowHours: 12 }),
    );
    setUrl("?demo=1&view=setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.getByLabelText("Round window")).toHaveValue(saved.draft.roundWindowHours);
  });

  it("saves the round length after the lock", async () => {
    setUrl("?demo=1&view=setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.change(screen.getByLabelText("Round window"), {
      target: { value: "36" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    expect(await screen.findByText("Settings saved.")).toBeInTheDocument();
    expect(screen.queryByText(/Preview: Night Shift Vol. 2 is ready/i)).not.toBeInTheDocument();
  });

  it("ties a rounds refusal to the rounds field and holds Continue", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup&setupProblem=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const message = "The event already has 7 rounds. A lower maximum would drop a planned round.";
    const field = screen.getByLabelText("Maximum rounds (optional)");
    expect(field).toHaveAttribute("aria-invalid", "true");
    const error = document.getElementById("rounds-error")!;
    expect(error).toHaveTextContent(message);
    expect(field.getAttribute("aria-describedby")).toContain("rounds-error");
    const next = screen.getByRole("button", { name: "Review settings" });
    expect(next).toBeDisabled();
    expect(next).toHaveAccessibleDescription(message);
    expect(screen.getByLabelText("Event name")).toBeInTheDocument();

    // The offered fix works: keep at least 7 rounds.
    fireEvent.change(field, { target: { value: "7" } });
    expect(next).toBeEnabled();
    expect(screen.queryByText(message, { exact: false })).not.toBeInTheDocument();
  });

  it("shows the rounds from the seeded tracks and keeps the maximum editable", async () => {
    setUrl("?demo=1&view=setup&state=join-seeded");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const rounds = screen.getByLabelText("Maximum rounds (optional)");
    expect(rounds).toHaveAttribute("placeholder", "12");
    expect(rounds).toHaveAccessibleDescription(/Leave it empty for 12 rounds, one per track\./);
    fireEvent.change(rounds, { target: { value: "8" } });
    expect(rounds).toHaveValue(8);
  });

  it("attaches a refused round length to the editing rounds field", async () => {
    setUrl("?demo=1&view=setup&state=join-seeded&setupProblem=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const rounds = screen.getByLabelText("Maximum rounds (optional)");
    expect(rounds).toHaveAttribute("aria-invalid", "true");
    expect(rounds.getAttribute("aria-describedby")).toContain("rounds-error");
    expect(document.getElementById("rounds-error")).toHaveTextContent(
      "The event already has 7 rounds. A lower maximum would drop a planned round.",
    );
  });

  it("shows a revealed event without a save action", async () => {
    setUrl("?demo=1&view=setup&state=published");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.getByText("The event is revealed.")).toBeInTheDocument();
    expect(
      screen.getByText(
        /Settings locked .+The event is revealed, so these settings stay as they are\./,
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Change channels, notifications/)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Save changes" })).not.toBeInTheDocument();
  });

  it("hides the empty change card after the reveal", async () => {
    setUrl("?demo=1&view=setup&state=published");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.queryByText("The reveal is done, so the settings stay as they are.")).toBeNull();
    expect(screen.getByText("Every field is read-only.", { exact: false })).toBeInTheDocument();
    expect(screen.getByLabelText("Round window")).toBeDisabled();
  });

  it("does not nest the readiness rows under Locked settings", async () => {
    setUrl("?demo=1&view=setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.queryByText("Readiness check")).toBeNull();
    expect(screen.queryByRole("list", { name: "Readiness check" })).toBeNull();
  });

  // D-117 removes quiet hours: no setup screen asks for them.
  it("asks for no quiet hours", async () => {
    for (const state of ["default", "seed-setup"]) {
      setUrl(`?demo=1&view=setup&state=${state}`);
      const { unmount } = render(<App />);
      await screen.findByRole("heading", { level: 1, name: "Event setup" });
      expect(screen.queryByLabelText("Quiet hours start")).toBeNull();
      expect(screen.queryByLabelText("Quiet hours end")).toBeNull();
      unmount();
    }
  });

  it("uses save words in edit mode and create words in create mode", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup&step=review");
    const { unmount } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.getByText("Check what will happen, then save your changes.")).toBeInTheDocument();
    expect(screen.queryByText("Check what will happen, then create the event.")).toBeNull();
    expect(screen.getByRole("button", { name: "Save changes" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Create event" })).toBeNull();
    unmount();

    setUrl("?demo=1&view=setup&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    // The create path has one step. It never borrows the save words.
    expect(screen.queryByText("Check and save")).toBeNull();
    expect(screen.queryByRole("button", { name: "Save changes" })).toBeNull();
    fireEvent.change(screen.getByLabelText("Event name"), {
      target: { value: "Spring Swap" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    expect(screen.getByText("Check what will happen, then create the event.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Create event" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Save changes" })).toBeNull();
  });

  // D-122: create and edit share one page and one review, with no step list.
  // scenario: Event setup uses one page to create and to edit
  it("edits on the same page as create, with no step list", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.queryByRole("list", { name: "Setup steps" })).toBeNull();
    expect(screen.getByText("Advanced", { selector: "summary" })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Event name"), { target: { value: "" } });
    expect(screen.getByRole("button", { name: "Review settings" })).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Event name"), { target: { value: "Spring Swap" } });
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    expect(screen.getByRole("button", { name: "Save changes" })).toBeEnabled();
  });

  it("creates the first event from an empty setup", async () => {
    setUrl("?demo=1&view=setup&state=empty&readiness=ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.getByText("New event draft")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Start another event" })).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Event name"), {
      target: { value: "First Swap" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Create event" }));
    expect(await screen.findByText(/Preview: First Swap is ready/i)).toBeInTheDocument();
  });

  it("creates one event when Create is pressed twice", async () => {
    let fail: (error: unknown) => void = () => undefined;
    vi.mocked(createEvent).mockReturnValue(
      new Promise((_resolve, reject) => {
        fail = reject;
      }),
    );
    setUrl("?demo=1&view=setup&state=empty&readiness=ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.change(screen.getByLabelText("Event name"), {
      target: { value: "First Swap" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    const create = screen.getByRole("button", { name: "Create event" });
    fireEvent.click(create);
    fireEvent.click(create);
    expect(createEvent).toHaveBeenCalledTimes(1);
    await act(async () => fail(new Error("Stop the test.")));
  });

  it("shows the fixed expiry rule, the reminder, and the zoned release setting", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByRole("radio", { name: /Queue/ }));
    // D-122: no expected-tracks number.
    expect(screen.queryByLabelText("Expected tracks")).toBeNull();
    expect(screen.queryByLabelText("Expected songs")).toBeNull();
    // D-118: expiry is fixed behaviour, stated in one line.
    expect(screen.queryByLabelText("Expiry protection")).toBeNull();
    expect(screen.queryByLabelText("Re-offer after expiry")).toBeNull();
    expect(screen.getByText(/only as a last resort/)).toBeInTheDocument();
    expect(screen.getByLabelText("Claim reminder")).toHaveValue("6");
    expect(screen.getByLabelText("Release time")).toHaveAttribute("type", "text");
    expect(document.getElementById("queue-release-help")).toHaveTextContent(
      /The second batch follows two hours later/,
    );
  });

  it("refuses a claim reminder at the end of the claim window", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByRole("radio", { name: /Queue/ }));
    fireEvent.change(screen.getByLabelText("Claim window"), {
      target: { value: "6" },
    });
    fireEvent.change(screen.getByLabelText("Claim reminder"), {
      target: { value: "6" },
    });
    expect(
      screen.getAllByText(/claim reminder must be before the end of the 6-hour/i).length,
    ).toBeGreaterThan(0);
    expect(screen.getByRole("button", { name: "Review settings" })).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Claim window"), {
      target: { value: "12" },
    });
    expect(screen.queryByText(/claim reminder must be before/i)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Review settings" })).toBeEnabled();
  });

  // scenario: A classic event ignores the queue claim reminder
  it("saves a classic event after an invalid queue reminder", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByRole("radio", { name: /Queue/ }));
    fireEvent.change(screen.getByLabelText("Claim window"), {
      target: { value: "6" },
    });
    fireEvent.change(screen.getByLabelText("Claim reminder"), {
      target: { value: "6" },
    });
    expect(screen.getByRole("button", { name: "Review settings" })).toBeDisabled();
    fireEvent.click(screen.getByRole("radio", { name: /Rounds/ }));
    expect(screen.getByRole("button", { name: "Review settings" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    expect(screen.getByRole("button", { name: "Save changes" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    expect(await screen.findByText("Settings saved.")).toBeInTheDocument();
  });

  it("shows the fill-in flow and both fill-in windows", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    expect(screen.getAllByLabelText("Fill-in flow")).toHaveLength(1);
    expect(screen.getByLabelText("Fill-in flow")).toHaveValue("host_appoints");
    // An appointment sets its own due time: no windows to set.
    expect(screen.queryByLabelText("Fill-in claim window")).toBeNull();
    fireEvent.change(screen.getByLabelText("Fill-in flow"), { target: { value: "host_list" } });
    expect(screen.getByLabelText("Fill-in claim window")).toHaveValue(6);
    expect(screen.getByLabelText("Fill-in edit window")).toHaveValue(24);
  });

  it("uses roster lookup groups and disables the manual fields", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.change(screen.getByLabelText("Group suggestion"), {
      target: { value: "Lookup" },
    });
    expect(screen.getByLabelText("People per group")).toBeDisabled();
    expect(screen.getByLabelText("People per group")).toHaveAttribute(
      "placeholder",
      "From the participants",
    );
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
    expect(screen.getByText("1 of 12")).toBeInTheDocument();
  });

  // MSW-277: a host command must never say it worked and not work.
  it("pauses the event, then shows the banner and Resume", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    expect(screen.queryByRole("button", { name: "Resume" })).toBeNull();
    fireEvent.click(await screen.findByRole("button", { name: "Pause the event" }));
    expect(await screen.findByText("Event paused. Deadlines are on hold.")).toBeInTheDocument();
    // The screen agrees with the toast: the banner is here and Pause is gone.
    expect(await screen.findByRole("heading", { name: /^Paused/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Resume" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Pause the event" })).toBeNull();
    // Every time is on hold, and the header says so.
    expect(await screen.findByText(/Paused · no deadline runs/)).toBeInTheDocument();
  });

  it("resumes the event and clears the paused header", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(await screen.findByRole("button", { name: "Pause the event" }));
    const resume = await screen.findByRole("button", { name: "Resume" });
    fireEvent.click(resume);
    expect(
      await screen.findByText(/Event resumed. (No deadline moved|Every open deadline moved)/),
    ).toBeInTheDocument();
    // The banner is gone and the exchange round is back.
    await waitFor(() => {
      expect(screen.queryByRole("heading", { name: /^Paused/ })).not.toBeInTheDocument();
    });
    expect(await screen.findByRole("button", { name: "Pause the event" })).toBeInTheDocument();
  });

  it("keeps the round end in the timeline when one turn is extended", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    // R1 #16: the timeline states the instant once; the header says "ago".
    const description = () => document.querySelector(".timeline-line")?.textContent ?? "";
    // D-118: both open turns are past the round deadline.
    expect(description()).toMatch(/Round 3 deadline passed Fri 27 Nov · 18:00/);
    fireEvent.click((await screen.findAllByRole("button", { name: /Extend 6 hours/ }))[0]!);
    expect(await screen.findByText(/has 6 more hours\./)).toBeInTheDocument();
    // The extension moves one turn, never the whole round.
    await waitFor(() =>
      expect(description()).toMatch(/Round 3 deadline passed Fri 27 Nov · 18:00/),
    );
  });

  it("saves the handover sheet in the preview without a raw error", async () => {
    const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Handover sheet" }));
    const dialog = await screen.findByRole("dialog", { name: "Handover sheet" });
    // The sheet has loaded when its save controls leave the waiting state.
    const save = within(dialog).getByRole("button", { name: "Save CSV" });
    await waitFor(() => expect(save).toBeEnabled());
    fireEvent.click(save);
    expect(await screen.findByText(/Handover CSV saved to your downloads/)).toBeInTheDocument();
    expect(screen.queryByText(/Cannot read properties/)).toBeNull();
    expect(screen.queryByText(/Could not/)).toBeNull();
    const link = click.mock.instances[0] as unknown as HTMLAnchorElement;
    expect(link.download).toBe("monsquaz-handover.csv");
    expect(link.href.startsWith("data:text/csv")).toBe(true);
    click.mockRestore();
  });

  it("pauses a participant from the roster", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Participants/ }));
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Pause offers" }));
    expect(await screen.findByText(/this changes nothing here/i)).toBeInTheDocument();
  });

  it.each(rowMenuCases)(
    "runs the $item row-menu item with a mouse in $scenario",
    async ({ scenario, item, effect }) => {
      setUrl(scenario);
      render(<App />);
      const menu = await openParticipantMenu();
      pressWithMouse(within(menu).getByRole("menuitem", { name: item }));
      expect(await screen.findByText(effect)).toBeInTheDocument();
    },
  );

  it.each(rowMenuCases)(
    "runs the $item row-menu item with a keyboard in $scenario",
    async ({ scenario, item, effect }) => {
      setUrl(scenario);
      render(<App />);
      const menu = await openParticipantMenu();
      const target = within(menu).getByRole("menuitem", { name: item });
      // Enter and Space on a focused button produce a click with no pointer press.
      target.focus();
      fireEvent.click(target);
      expect(await screen.findByText(effect)).toBeInTheDocument();
    },
  );

  it("marks a participant as left only after two confirmations", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Participants/ }));
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Mark as left…" }));
    expect(screen.getByText(/Noor is not editing a track now/)).toBeInTheDocument();
    expect(screen.getByText(/You can ask them to return; they must accept/i)).toBeInTheDocument();
    const first = screen.getByRole("button", { name: "Mark as left" });
    expect(first).toHaveClass("dialog__danger-action");
    fireEvent.click(first);
    fireEvent.click(screen.getByRole("button", { name: "Mark as left now" }));
    expect(await screen.findByText(/this changes nothing here/i)).toBeInTheDocument();
  });

  it("states the leave consequence for the mode", async () => {
    setUrl("?demo=1&view=people");
    const { unmount } = render(<App />);
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Priya" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Mark as left…" }));
    expect(
      screen.getByText(
        "After: Zeynep's track has no one editing it in Round 3. You choose who takes the track.",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText(/back to the queue/i)).toBeNull();
    unmount();
    setUrl("?demo=1&state=queue&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Mark as left…" }));
    expect(screen.getByText("Before: Noor is editing Mateus' track · Step 1.")).toBeInTheDocument();
    expect(
      screen.getByText("After: Mateus' track goes back to the queue unchanged."),
    ).toBeInTheDocument();
  });

  it("cancels a leave without a change", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Participants/ }));
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Mark as left…" }));
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByText(/Noor is not editing a track now/)).not.toBeInTheDocument();
    expect(screen.queryByText(/this changes nothing here/i)).not.toBeInTheDocument();
  });

  it("shows the no-token restore result in the demo with bot=0", async () => {
    setUrl("?demo=1&view=settings&bot=0&dialog=restore&restore=done");
    render(<App />);
    expect(
      await screen.findByText(/this computer has no bot key/i, {}, { timeout: 5000 }),
    ).toBeInTheDocument();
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
    expect(await screen.findByText(/this changes nothing here/i)).toBeInTheDocument();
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
    expect(document.querySelectorAll(".matrix__row--match").length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole("button", { name: "Preview one participant's turns" }));
    expect(
      screen.getByText(/only this sample participant's assignments are visible/i),
    ).toBeInTheDocument();
    expect(screen.getByText("Participant preview.")).toBeInTheDocument();
    expect(screen.queryByText("Groups")).not.toBeInTheDocument();
    expect(document.querySelectorAll(".matrix__row--match").length).toBe(0);
    expect(screen.queryByRole("button", { name: "Group A" })).not.toBeInTheDocument();
  });

  it("filters the planner by group and shows the rotation phases", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Schedule/ }));
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    expect(screen.getByText(/Phase 1 · R/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Group A" }));
    expect(screen.getByRole("button", { name: "Group A" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText(/Highlighting Group A · \d+ tracks/)).toBeInTheDocument();
    expect(document.querySelectorAll(".matrix__row--match").length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole("button", { name: "Every group" }));
    expect(document.querySelectorAll(".matrix__row--match").length).toBe(0);
  });

  it("confirms before locking the schedule", async () => {
    setUrl("?demo=1&state=not-started");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Schedule/ }));
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    fireEvent.click(screen.getByRole("button", { name: "Lock schedule" }));
    expect(screen.getByRole("dialog", { name: "Lock this schedule?" })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(screen.queryByRole("dialog", { name: "Command palette" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog", { name: "Lock this schedule?" })).not.toBeInTheDocument();
  });

  it("refuses the lock while empty cells exist and names them", async () => {
    setUrl("?demo=1&state=flexible");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Schedule/ }));
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    expect(screen.getByText("Draft · 15 empty spots")).toBeInTheDocument();
    const lock = screen.getByRole("button", { name: "Lock schedule" });
    expect(lock).toBeDisabled();
    expect(screen.getByText(/15 cells are empty: R05 /)).toBeInTheDocument();
    expect(screen.getByText(/and 11 more/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Lock with empty spots…" }));
    const dialog = screen.getByRole("dialog", {
      name: "Lock with empty spots?",
    });
    expect(within(dialog).getByText(/15 planned spots stay empty/)).toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", { name: "Lock with 15 empty spots" }),
    ).toBeInTheDocument();
    expect(within(dialog).getAllByText(/^Round 5, /).length).toBeGreaterThan(0);
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("generates a preview schedule from the planner", async () => {
    setUrl("?demo=1&state=not-started");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: /Schedule/ }));
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" });
    fireEvent.click(screen.getByRole("button", { name: "Replace draft…" }));
    fireEvent.click(screen.getByRole("button", { name: "Replace draft" }));
    expect(await screen.findByText(/this changes nothing here/i)).toBeInTheDocument();
  });

  // scenario: A rejected bot token asks for a new token
  it("opens the replace-key path when Discord rejected the key", async () => {
    setUrl("?demo=1&view=settings&state=offline");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expect(screen.getAllByText(/Discord rejected the bot key/i).length).toBeGreaterThan(0);
    // The other settings stay: the server row still names the server.
    expect(screen.getByText("Server")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Reconnect bot" })).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: "Reconnect bot" }));
    const dialog = await screen.findByRole("dialog", { name: "Connect the Discord bot" });
    expect(within(dialog).getByLabelText("Bot key (a long password you copy)")).toBeInTheDocument();
    expect(within(dialog).queryByText(/You do not need to paste it again/i)).toBeNull();
  });

  it("keeps the command palette closed in a read-only event", async () => {
    setUrl("?demo=1&view=mission&backup=foreign");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const trigger = document.querySelector<HTMLButtonElement>(".command-trigger");
    expect(trigger).not.toBeNull();
    expect(trigger).toBeDisabled();
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    expect(screen.queryByRole("combobox", { name: "Search commands" })).toBeNull();
  });

  it("validates a bot token and maps channels", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Manage bot" }));
    fireEvent.click(screen.getByRole("button", { name: "Paste a new key" }));
    expect(screen.getByRole("dialog", { name: "Connect the Discord bot" })).toBeInTheDocument();
    const token = screen.getByLabelText("Bot key (a long password you copy)");
    expect(token).toHaveAttribute("type", "password");
    fireEvent.change(token, {
      target: {
        value: "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    // Save stays disabled until the key is checked.
    expect(screen.getByRole("button", { name: "Save connection" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Check key" }));
    expect(await screen.findByText(/key accepted/i)).toBeInTheDocument();
    expect(screen.getByLabelText("Server")).toBeInTheDocument();
    expect(screen.getByLabelText("Announcement channel")).toHaveValue("1184276040001");
    expect(screen.getByLabelText("Reveal channel")).toHaveValue("1184276040002");
  });

  it("accepts one visible text channel and saves it for both posts", async () => {
    setUrl("?demo=1&view=settings&dialog=bot&botChannels=one");
    render(<App />);
    expect(
      await screen.findByRole("dialog", { name: "Connect the Discord bot" }),
    ).toBeInTheDocument();
    expect(await screen.findByLabelText("Announcement channel")).toHaveValue("1184276040001");
    expect(screen.getByLabelText("Reveal channel")).toHaveValue("1184276040001");
    // PICK: the only visible channel, for both the announcement and the reveal.
    expect(
      screen.getByText(
        "The reveal will post in #swap-announcements too. A separate #reveal channel keeps it apart; you can change this later.",
      ),
    ).toBeInTheDocument();
    const save = screen.getByRole("button", { name: "Save connection" });
    expect(save).toBeEnabled();
    fireEvent.click(save);
    expect(
      await screen.findByText(/connection saved\. the test message is the last step/i),
    ).toBeInTheDocument();
  });

  it("shows the same-channel note only when both pickers match", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Manage bot" }));
    fireEvent.click(screen.getByRole("button", { name: "Paste a new key" }));
    fireEvent.change(screen.getByLabelText("Bot key (a long password you copy)"), {
      target: {
        value: "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check key" }));
    await screen.findByText(/key accepted/i);
    expect(screen.queryByText(/the reveal will post in/i)).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Reveal channel"), {
      target: { value: "1184276040001" },
    });
    expect(screen.getByText(/the reveal will post in #swap-announcements/i)).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Reveal channel"), {
      target: { value: "1184276040002" },
    });
    expect(screen.queryByText(/the reveal will post in/i)).not.toBeInTheDocument();
  });

  it("blocks the save when the bot can see no text channel", async () => {
    setUrl("?demo=1&view=settings&dialog=bot&botChannels=none");
    render(<App />);
    expect(
      await screen.findByRole("dialog", { name: "Connect the Discord bot" }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Check for new servers" }));
    expect(
      await screen.findByText(/this server has no text channels that the bot can see/i),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Save connection" })).toBeDisabled();
  });

  it("maps an optional host channel for the bot lock message", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expect(screen.getAllByText("Host channel").length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole("button", { name: "Manage bot" }));
    fireEvent.click(screen.getByRole("button", { name: "Paste a new key" }));
    const dialog = screen.getByRole("dialog", { name: "Connect the Discord bot" });
    fireEvent.change(screen.getByLabelText("Bot key (a long password you copy)"), {
      target: {
        value: "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check key" }));
    await screen.findByText(/key accepted/i);
    const host = within(dialog).getByLabelText("Host channel");
    // DEFAULT: empty means the announcement channel.
    expect(host).toHaveValue("");
    expect(host).toHaveAccessibleDescription(
      "Host channel for host alerts. Optional. When empty, alerts go to the announcement channel. The bot also keeps a short note there that says which computer runs it.",
    );
    fireEvent.change(host, { target: { value: "1184276040004" } });
    fireEvent.click(screen.getByRole("button", { name: "Save connection" }));
    await screen.findByText(/connection saved\. the test message is the last step/i);
    expect(within(dialog).getByText("#swap-help")).toBeInTheDocument();
  });

  it("rejects a malformed token before any Discord request", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Manage bot" }));
    fireEvent.click(screen.getByRole("button", { name: "Paste a new key" }));
    fireEvent.change(screen.getByLabelText("Bot key (a long password you copy)"), {
      target: { value: "short" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check key" }));
    expect(await screen.findByText(/discord rejected this key/i)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Save connection" })).toBeDisabled();
  });

  it("invalidates the validated identity when the token changes", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Manage bot" }));
    fireEvent.click(screen.getByRole("button", { name: "Paste a new key" }));
    const dialog = screen.getByRole("dialog", { name: "Connect the Discord bot" });
    const token = screen.getByLabelText("Bot key (a long password you copy)");
    fireEvent.change(token, {
      target: {
        value: "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check key" }));
    await screen.findByText(/key accepted/i, {}, { timeout: 3_000 });
    expect(within(dialog).getByText("Monsquaz Bot")).toBeInTheDocument();
    expect(within(dialog).queryByText(/1184276038192/)).not.toBeInTheDocument();
    fireEvent.change(token, {
      target: {
        value: "dddddddddddddddddddddddd.eeeeee.fffffffffffffffffffffffffff",
      },
    });
    expect(within(dialog).queryByText(/Monsquaz Bot/)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Save connection" })).toBeDisabled();
  });

  it("saves the bot connection and clears the token from the form", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Manage bot" }));
    fireEvent.click(screen.getByRole("button", { name: "Paste a new key" }));
    const token = screen.getByLabelText("Bot key (a long password you copy)");
    fireEvent.change(token, {
      target: {
        value: "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check key" }));
    await screen.findByText(/key accepted/i);
    fireEvent.click(screen.getByRole("button", { name: "Save connection" }));
    expect(
      await screen.findByText(/connection saved\. the test message is the last step/i),
    ).toBeInTheDocument();
    // The key stays in the keychain, so the form closes the paste field.
    expect(screen.queryByLabelText("Bot key (a long password you copy)")).toBeNull();
    expect(
      screen.queryByDisplayValue("aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc"),
    ).not.toBeInTheDocument();
  });

  it("sends the test to the bot owner after the save", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Manage bot" }));
    fireEvent.click(screen.getByRole("button", { name: "Paste a new key" }));
    fireEvent.change(screen.getByLabelText("Bot key (a long password you copy)"), {
      target: {
        value: "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check key" }));
    await screen.findByText(/key accepted/i);
    fireEvent.click(screen.getByRole("button", { name: "Save connection" }));
    await screen.findByText(/connection saved\. the test message is the last step/i);
    // D-077: the owner is the default recipient; no user ID to type.
    expect(screen.queryByText(/Developer Mode|User ID/i)).not.toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: /test/i })).not.toBeInTheDocument();
    expect(
      screen.getByText(/the test goes to you \(Robin\), because you made the bot/i),
    ).toBeInTheDocument();
    expect(screen.queryByLabelText(/user id/i)).toBeNull();
    fireEvent.click(
      screen.getByRole("button", {
        name: "Send a test message (optional)",
      }),
    );
    expect(
      await screen.findByText("Test preview: the test message to Robin is not sent in this build."),
    ).toBeInTheDocument();
  });

  it("keeps the bot owner and the intent across the save merge", () => {
    const base = {
      botConfigured: true,
      botIdentity: "Monsquaz Bot",
      tokenStorage: "keychain",
      guildId: "10",
      guildName: "Night Shift",
      announcementChannelId: "11",
      announcementChannelName: "swap-announcements",
      revealChannelId: "12",
      revealChannelName: "swap-reveal",
      hostChannelId: "",
      hostChannelName: "",
      dmFallback: true,
      timezone: "Europe/Stockholm",
      theme: "dark",
      notifications: { deadlines: true, botOffline: true, releases: true },
    } as HostSettings;
    const merged = mergeBotSettings(base, {
      ...base,
      botOwnerId: "77",
      botOwnerName: "Mira",
      botMembersIntent: true,
    });
    expect(merged.botOwnerId).toBe("77");
    expect(merged.botOwnerName).toBe("Mira");
    expect(merged.botMembersIntent).toBe(true);
  });

  it("reopens the saved connection with the owner", async () => {
    setUrl("?demo=1&view=settings&dialog=bot&botIntent=on");
    render(<App />);
    expect(
      await screen.findByRole("dialog", { name: "Connect the Discord bot" }),
    ).toBeInTheDocument();
    expect(
      screen.getByText("The test goes to you (Robin), because you made the bot."),
    ).toBeInTheDocument();
    expect(screen.queryByLabelText(/user id/i)).toBeNull();
  });

  it("searches for a server member and sends to that member", async () => {
    setUrl("?demo=1&view=settings&dialog=bot");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Connect the Discord bot",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Send to someone else" }));
    const picker = await within(dialog).findByRole("combobox", {
      name: "Send a test direct message",
    });
    fireEvent.change(picker, { target: { value: "Mi" } });
    const option = await within(dialog).findByRole("option", { name: /Mira/ });
    fireEvent.click(option);
    fireEvent.click(within(dialog).getByRole("button", { name: "Send test" }));
    expect(
      await within(dialog).findByText(
        "Test preview: the test message to Mira is not sent in this build.",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByLabelText(/user id/i)).toBeNull();
  });

  it("still sends to the owner without a search", async () => {
    setUrl("?demo=1&view=settings&dialog=bot");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Connect the Discord bot",
    });
    expect(
      within(dialog).getByRole("button", { name: "Send to someone else" }),
    ).toBeInTheDocument();
    fireEvent.click(
      within(dialog).getByRole("button", {
        name: "Send a test message (optional)",
      }),
    );
    expect(
      await within(dialog).findByText(
        "Test preview: the test message to Robin is not sent in this build.",
      ),
    ).toBeInTheDocument();
  });

  it("asks for a person when the owner is unknown", async () => {
    setUrl("?demo=1&view=settings&dialog=bot&botOwner=none");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Connect the Discord bot",
    });
    expect(
      await within(dialog).findByRole("combobox", { name: "Send a test direct message" }),
    ).toBeInTheDocument();
  });

  it("sends the test direct message to a picked server member", async () => {
    setUrl("?demo=1&view=settings&dialog=bot");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Connect the Discord bot",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Send to someone else" }));
    const picker = await within(dialog).findByRole("combobox", {
      name: "Send a test direct message",
    });
    fireEvent.change(picker, { target: { value: "Mi" } });
    fireEvent.click(await within(dialog).findByRole("option", { name: /Mira/ }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Send test" }));
    expect(
      await within(dialog).findByText(
        /Test preview: the test message to Mira is not sent in this build/i,
      ),
    ).toBeInTheDocument();
  });

  it("offers a session-only fallback when the keychain is unavailable", async () => {
    setUrl("?demo=1&view=settings&dialog=bot&botKeychain=down");
    render(<App />);
    expect(
      await screen.findByRole("dialog", { name: "Connect the Discord bot" }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Paste a new key" }));
    fireEvent.change(screen.getByLabelText("Bot key (a long password you copy)"), {
      target: {
        value: "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check key" }));
    await screen.findByText(/key accepted/i);
    fireEvent.click(screen.getByRole("button", { name: "Save connection" }));
    expect(await screen.findByText(/does not provide a keychain/i)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Save connection" })).toBeDisabled();
    fireEvent.click(screen.getByRole("checkbox", { name: /use this session only/i }));
    expect(screen.getByRole("button", { name: "Save for this session" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "Save for this session" }));
    expect(await screen.findByText(/connection saved for this session only/i)).toBeInTheDocument();
  });

  it("removes the stored connection after confirmation", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expect(screen.getByText("Connected")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Manage bot" }));
    fireEvent.click(screen.getByRole("button", { name: "Remove connection" }));
    fireEvent.click(screen.getByRole("button", { name: "Confirm remove connection" }));
    expect(await screen.findByText(/connection removed/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(await screen.findByRole("button", { name: "Add bot key" })).toBeInTheDocument();
    expect(screen.getByText("Not configured")).toBeInTheDocument();
  });

  it("opens the bot key field from the restore check that names another bot", async () => {
    setUrl("?demo=1&view=settings&backup=restore-other-bot&scroll=backups");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    fireEvent.click(await screen.findByRole("button", { name: "Paste a new key" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Connect the Discord bot",
    });
    expect(within(dialog).getByLabelText("Bot key (a long password you copy)")).toBeInTheDocument();
  });

  it("states the missing bot key once in Settings", async () => {
    setUrl("?demo=1&view=settings&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expect(screen.getByText("Not configured")).toBeInTheDocument();
    // No second and third sentence about the same absence.
    expect(screen.queryByText("No bot key is stored.")).toBeNull();
    expect(screen.queryByText("Not connected.")).toBeNull();
    expect(screen.queryByText("Not stored.")).toBeNull();
  });

  it("offers a notification test in settings", async () => {
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("heading", {
      level: 1,
      name: "Settings",
    });
    fireEvent.click(screen.getByRole("button", { name: "Send test notification" }));
    expect(
      await screen.findByText("Preview: native notifications are not sent in this build."),
    ).toBeInTheDocument();
  });

  it("keeps the active command in view, the page inert, and one status region", async () => {
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    setUrl("?demo=1&view=mission");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    const palette = screen.getByRole("dialog", { name: "Command palette" });
    // The page behind the palette takes no focus or clicks.
    expect(document.querySelector(".app")).toHaveAttribute("inert");
    const status = within(palette).getByRole("status");
    expect(status).toBeEmptyDOMElement();
    scroll.mockClear();
    fireEvent.keyDown(document, { key: "ArrowDown" });
    await waitFor(() => expect(scroll).toHaveBeenCalled());
    fireEvent.change(within(palette).getByRole("combobox"), { target: { value: "zzzz" } });
    expect(within(palette).getByRole("status")).toBe(status);
    expect(status).toHaveTextContent("No commands match");
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() => expect(document.querySelector(".app")).not.toHaveAttribute("inert"));
  });

  it("shows a published reveal as Revealed with one untitled name and one notice", async () => {
    setUrl("?demo=1&state=published&view=reveal");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    const nav = screen.getByRole("navigation", { name: "Main" });
    expect(await within(nav).findByText("Revealed")).toBeInTheDocument();
    const phase = screen.getByRole("navigation", { name: "Event phase" });
    expect(within(phase).getByText("Reveal")).toHaveAttribute("aria-current", "step");
    // The header says it is published; no second banner repeats it.
    expect(screen.queryByText(/The reveal is public\./)).toBeNull();
  });
  // scenario: The mission reveal and the reveal show use one publish dialog

  it("states the album without a comment demand in the publish dialog", async () => {
    setUrl("?demo=1&view=reveal&state=reveal-ready&stream=0&dialog=publish");
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: "Publish the reveal?" });
    expect(within(dialog).getByText(/The album has \d+ tracks?\./)).toBeInTheDocument();
    expect(within(dialog).queryByText(/Check every comment first/i)).toBeNull();
    expect(within(dialog).queryByRole("button", { name: "Open comments" })).toBeNull();
  });

  it("does not open the publish dialog while publishing is blocked", async () => {
    setUrl("?demo=1&view=reveal&stream=0&dialog=publish&blocked=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Reveal show" });
    expect(await screen.findByRole("button", { name: "Publish reveal" })).toBeDisabled();
    expect(screen.queryByRole("dialog")).toBeNull();
    // One placeholder for a missing title, in the list and the heading.
    expect(screen.queryByText("Untitled")).toBeNull();
    // An untitled row names its seed owner, so the list is still scannable
    // when several tracks have no title (MSW-262, D-113).
    expect(screen.getAllByText(/^[A-Z][\p{L} ]+'s track$/u).length).toBeGreaterThan(1);
  });
  // scenario: The reveal is refused while work is pending

  it("leads with the album, then one action per blocked turn", async () => {
    setUrl("?demo=1&view=reveal&stream=0&state=dense");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    // R1 #3: rounds remain, so the gate is the preview line, not a count.
    const summary = await screen.findByText(/^Preview\. Round \d+ of \d+ is still running\./);
    const album = screen.getByRole("navigation", { name: "Album order" });
    const list = document.getElementById("publish-blockers");
    expect(list).not.toBeNull();
    // The decision, the album, and the real content come before the list.
    expect(summary.compareDocumentPosition(list!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(album.compareDocumentPosition(list!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const rows = within(list!).getAllByRole("listitem");
    expect(rows.length).toBeGreaterThanOrEqual(10);
    // One action per row; the long options move to the menu.
    expect(within(rows[0]!).getAllByRole("button")).toHaveLength(1);
    expect(within(rows[0]!).getByRole("button", { name: "Fix this turn" })).toBeInTheDocument();
    expect(rows[0]).not.toHaveTextContent("Mark the turn missed");
  });

  it("marks each album row ready or blocked and keeps the gate to one line", async () => {
    setUrl("?demo=1&view=reveal&stream=0&state=dense");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    const album = screen.getByRole("navigation", { name: "Album order" });
    const rows = within(album).getAllByRole("listitem");
    for (const row of rows) {
      expect(within(row).getByText(/^(Ready|Blocked)$/)).toBeInTheDocument();
    }
    expect(within(album).getAllByText("Blocked")).toHaveLength(10);
    // The row marks replace the long paragraph and its button.
    const gate = document.querySelector(".reveal-gate");
    expect(gate).not.toBeNull();
    // R1 #3: an open round is not a decision, so the gate says Preview.
    expect(gate).toHaveTextContent(/^Preview\. Round 6 of \d+ is still running\./);
    expect(gate).not.toHaveTextContent(/need a decision/);
    expect(within(gate as HTMLElement).queryByRole("button")).toBeNull();
    expect(screen.queryByText(/The tracks are listed after the album/)).toBeNull();
    expect(screen.queryByRole("button", { name: "Review the tracks" })).toBeNull();
  });

  it("names the sidebar round and the seed owner in the blocked notice", async () => {
    setUrl("?demo=1&view=reveal&stream=0&dialog=publish&state=dense");
    render(<App />);
    await screen.findByRole("button", { name: /Show names|Hide names/ });
    const nav = screen.getByRole("navigation", { name: "Main" });
    expect(await within(nav).findByText("Round 6")).toBeInTheDocument();
    const list = document.getElementById("publish-blockers");
    expect(list).not.toBeNull();
    // D-113: the notice names the seed owner, never a track code.
    expect(list).toHaveTextContent(/Round 6, \S+'s track/);
    expect(list?.textContent ?? "").not.toMatch(/\bS[0-9A-Z]{5}\b/);
  });

  it("warns about untitled tracks and offers a fix for each", async () => {
    setUrl("?demo=1&view=reveal&stream=0&state=reveal-ready&titles=missing&dialog=publish");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Publish the reveal?",
    });
    expect(within(dialog).getByText(/4 tracks have no title/i)).toBeInTheDocument();
    const fixes = within(dialog).getAllByRole("button", {
      name: "Name this track",
    });
    expect(fixes).toHaveLength(4);
    fireEvent.click(fixes[0]!);
    // MSW-254: the title field is in this dialog, and the dialog stays open.
    const field = within(dialog).getByLabelText("Title for track 1");
    await waitFor(() => expect(field).toHaveFocus());
    expect(screen.getByRole("dialog", { name: "Publish the reveal?" })).toBeInTheDocument();
  });

  it("names a track in the publish dialog while names are hidden", async () => {
    // stream defaults to hidden; the warning must not send the host to Show
    // names, which covers the dialog and publishes identities.
    setUrl("?demo=1&view=reveal&state=reveal-ready&titles=missing&dialog=publish");
    render(<App />);
    const dialog = await screen.findByRole("dialog", {
      name: "Publish the reveal?",
    });
    expect(dialog).not.toHaveTextContent(/Show names/i);
    expect(within(dialog).getAllByRole("button", { name: "Name this track" })).toHaveLength(4);
  });

  it("shows a recoverable error state", async () => {
    setUrl("?demo=1&state=error");
    render(<App />);
    await screen.findByText("MSW-UI-001");
    const alert = screen
      .getAllByRole("alert")
      .find((node) => node.textContent?.includes("MSW-UI-001"));
    expect(alert).toHaveTextContent("MSW-UI-001");
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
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
    fireEvent.click(screen.getByRole("button", { name: "Send test notification" }));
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
    vi.mocked(sendTestNotification).mockResolvedValueOnce("Test notification sent.");
    await showNotificationToast();
    expect(screen.getByText("Test notification sent.")).toBeInTheDocument();
    await advance(4999);
    expect(screen.getByText("Test notification sent.")).toBeInTheDocument();
    await advance(2);
    expect(screen.queryByText("Test notification sent.")).not.toBeInTheDocument();
  });

  it("expires an info toast after five seconds", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce(
      "Preview: native notifications are not sent in this build.",
    );
    await showNotificationToast();
    expect(
      screen.getByText("Preview: native notifications are not sent in this build."),
    ).toBeInTheDocument();
    await advance(5002);
    expect(
      screen.queryByText("Preview: native notifications are not sent in this build."),
    ).not.toBeInTheDocument();
  });

  it("reads the tone from the message", () => {
    expect(toastTone("Could not save the title.")).toBe("error");
    expect(
      toastTone("Warning: The event is deleted. The app could not clear one local copy."),
    ).toBe("warning");
    expect(toastTone("Resolve the claim cap in mission control.")).toBe("warning");
    expect(toastTone("Preview: this changes nothing here.")).toBe("info");
    expect(toastTone("Schedule saved as a new version.")).toBe("success");
  });

  it("pauses a success toast on hover and resumes on leave", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce("Test notification sent.");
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
    expect(screen.queryByText("Test notification sent.")).not.toBeInTheDocument();
  });

  it("pauses a success toast while focus is inside it", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce("Test notification sent.");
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
    expect(screen.queryByText("Test notification sent.")).not.toBeInTheDocument();
  });

  it("keeps an error toast after ten seconds", async () => {
    vi.mocked(sendTestNotification).mockRejectedValueOnce(new Error("offline"));
    await showNotificationToast();
    expect(screen.getByText("Could not send the test notification.")).toBeInTheDocument();
    await advance(10_000);
    expect(screen.getByText("Could not send the test notification.")).toBeInTheDocument();
  });

  it("clears a success toast on navigation", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce("Test notification sent.");
    await showNotificationToast();
    fireEvent.click(screen.getByRole("button", { name: /^Mission control/ }));
    await advance(0);
    expect(screen.queryByText("Test notification sent.")).not.toBeInTheDocument();
  });

  it("keeps an error toast on navigation", async () => {
    vi.mocked(sendTestNotification).mockRejectedValueOnce(new Error("offline"));
    await showNotificationToast();
    fireEvent.click(screen.getByRole("button", { name: /^Mission control/ }));
    await advance(0);
    expect(screen.getByText("Could not send the test notification.")).toBeInTheDocument();
  });

  it("clears a success toast when a dialog opens", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce("Test notification sent.");
    await showNotificationToast();
    fireEvent.click(screen.getByRole("button", { name: "Manage bot" }));
    await advance(0);
    expect(screen.queryByText("Test notification sent.")).not.toBeInTheDocument();
  });

  it("does not move focus when a toast expires", async () => {
    vi.mocked(sendTestNotification).mockResolvedValueOnce("Test notification sent.");
    await showNotificationToast();
    const settingsButton = screen.getByRole("button", { name: "Settings" });
    act(() => {
      settingsButton.focus();
    });
    await advance(5002);
    expect(screen.queryByText("Test notification sent.")).not.toBeInTheDocument();
    expect(document.activeElement).toBe(settingsButton);
  });
});

describe("classic seed round", () => {
  it("opens Round 1 after the host uploads a pack", async () => {
    setUrl("?demo=1&state=seed-setup&view=mission");
    render(<App />);
    expect(await screen.findByRole("heading", { name: "Round 1 · joining" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Upload a starter pack…" }));
    expect(await screen.findByText("demo-pack.zip · 11.8 MB")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Open Round 1" }));
    expect(await screen.findByText(/^Round 1 is open\./)).toBeInTheDocument();
  });

  it("shows a message when the file picker fails in the desktop app", async () => {
    const dialog = await import("@tauri-apps/plugin-dialog");
    vi.mocked(dialog.open).mockRejectedValueOnce(new Error("dialog.open not allowed"));
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {},
      configurable: true,
    });
    try {
      setUrl("?demo=1&state=seed-setup&view=mission");
      render(<App />);
      fireEvent.click(await screen.findByRole("button", { name: "Upload a starter pack…" }));
      expect(await screen.findByText(/dialog\.open not allowed/)).toBeInTheDocument();
    } finally {
      delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    }
  });

  it("opens Round 1 without an upload when the event has no pack", async () => {
    setUrl("?demo=1&state=seed-setup&view=mission&packType=None");
    render(<App />);
    expect(await screen.findByRole("heading", { name: "Round 1 · joining" })).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /Upload the starter pack/ }),
    ).not.toBeInTheDocument();
    expect(document.querySelector(".seed-round-card .card__subtitle")).toHaveTextContent(
      /Each person makes one track as their seed\. Round 1/,
    );
    const open = screen.getByRole("button", { name: "Open Round 1" });
    expect(open).toBeEnabled();
    fireEvent.click(open);
    expect(await screen.findByText("Round 1 is open.")).toBeInTheDocument();
  });

  it("confirms before the seed round closes and the roster locks", async () => {
    setUrl("?demo=1&state=join-phase&view=mission");
    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Close Round 1",
      }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Close Round 1?",
    });
    expect(
      within(dialog).getByText(/New seeds stop. This also closes joining./),
    ).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Close Round 1" }));
    expect(await screen.findByText(/Round 1 closed\./)).toBeInTheDocument();
  });
});

describe("flexible participation", () => {
  it("shows the coverage gaps from a flexible plan", async () => {
    setUrl("?demo=1&state=flexible&view=plan");
    render(<App />);
    expect(await screen.findByText("15 assignments are empty.")).toBeInTheDocument();
    expect(screen.getByText(/A lower claim cap or a turn no one can take/)).toBeInTheDocument();
    expect(screen.getByText(/Lock with empty spots, or replace the draft\./)).toBeInTheDocument();
  });
});

describe("queue", () => {
  it("shows the queue coverage and dispatches a wave", async () => {
    setUrl("?demo=1&state=queue&view=mission");
    render(<App />);
    expect(await screen.findByRole("heading", { name: "Queue" })).toBeInTheDocument();
    // Claims, offers out, and waiting come from one coverage count and add up
    // (MSW-264: "exposed" was not a word any host knows; MSW-285: waiting is
    // the claims still reachable under the cap).
    // R1 #7: one noun, three counts of one total.
    expect(
      screen.getByText("8 claimed · 2 offered, not claimed yet · 30 still to offer · 40 in all"),
    ).toBeInTheDocument();
    expect(screen.queryByText(/pairs are still open/)).toBeNull();
    // The event fact names both waves, so no 18:00 sits beside a 20:00.
    expect(screen.getByText("18:00 and 20:00 Europe/Stockholm, two batches")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Send now" }));
    expect(await screen.findByText("Batch sent: 4 offers.")).toBeInTheDocument();
  });
});

it("sets the fill-in flow and both fill-in windows", async () => {
  setUrl("?demo=1&view=setup&state=seed-setup");
  render(<App />);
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
  // D-122: the review and Back keep the values on the one setup page.
  fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
  fireEvent.click(screen.getByRole("button", { name: "Back" }));
  expect(screen.getByLabelText("Fill-in flow")).toHaveValue("auto_chain");
  expect(screen.getByLabelText("Fill-in claim window")).toHaveValue(12);
  expect(screen.getByLabelText("Fill-in edit window")).toHaveValue(48);
});

it("appoints the top eligible person in one click", async () => {
  setUrl("?demo=1&dialog=fillin&fillinFlow=host_appoints");
  render(<App />);
  const dialog = await screen.findByRole("dialog", {
    name: "Assign a fill-in",
  });
  fireEvent.click(await within(dialog).findByRole("button", { name: "Offer to Tove" }));
  expect(
    await screen.findByText("The offer is queued. The track waits until the person claims it."),
  ).toBeInTheDocument();
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Assign a fill-in" })).not.toBeInTheDocument(),
  );
});

it("keeps the dialog open with the error when the offer fails", async () => {
  setUrl("?demo=1&dialog=fillin&fillinFlow=host_appoints&fillinFail=1");
  render(<App />);
  const dialog = await screen.findByRole("dialog", {
    name: "Assign a fill-in",
  });
  fireEvent.click(await within(dialog).findByRole("button", { name: "Offer to Tove" }));
  expect(await within(dialog).findByText(/The offer could not be sent/)).toBeInTheDocument();
  expect(screen.getByRole("dialog", { name: "Assign a fill-in" })).toBeInTheDocument();
});

it("builds an ordered list only for the host list flow", async () => {
  setUrl("?demo=1&dialog=fillin&fillinFlow=host_list");
  render(<App />);
  const dialog = await screen.findByRole("dialog", {
    name: "Assign a fill-in",
  });
  expect(await within(dialog).findByText(/1. Tove/)).toBeInTheDocument();
  expect(within(dialog).getByText(/2. Jules/)).toBeInTheDocument();
  // The dialog states the offer order once, in the list's own help.
  expect(within(dialog).getAllByText(/one person at a time/)).toHaveLength(1);
  expect(
    within(dialog).queryByRole("button", { name: "Offer in list order" }),
  ).not.toBeInTheDocument();
  // People in the list leave the candidates; the first Up is faded, not
  // pressed.
  expect(within(dialog).queryByRole("button", { name: /^Added/ })).toBeNull();
  expect(within(dialog).getByText("Every eligible person is in the list.")).toBeInTheDocument();
  expect(within(dialog).getByRole("button", { name: "Move Tove up" })).toHaveAttribute(
    "aria-disabled",
    "true",
  );
  fireEvent.click(within(dialog).getByRole("button", { name: "Move Tove down" }));
  expect(within(dialog).getByText(/1. Jules/)).toBeInTheDocument();
  fireEvent.click(
    within(dialog).getByRole("button", {
      name: "Remove Jules from the list",
    }),
  );
  expect(
    within(dialog.querySelector(".ordered-picker")!).queryByText(/Jules/),
  ).not.toBeInTheDocument();
  expect(within(dialog).getByRole("button", { name: "Add Jules to the list" })).toBeInTheDocument();
  expect(within(dialog).getByRole("button", { name: "Start list (1)" })).toBeEnabled();
});
// scenario: The fill-in review offers no pass for a turn that cannot be passed

// scenario: The fill-in review explains a track that no one can take
it("explains an empty candidate list and offers the real escapes", async () => {
  setUrl("?demo=1&dialog=fillin&fillinFlow=host_appoints&fillinEmpty=1");
  render(<App />);
  const dialog = await screen.findByRole("dialog", {
    name: "Assign a fill-in",
  });
  expect(await within(dialog).findByText("No one can take this track now.")).toBeInTheDocument();
  expect(within(dialog).getByText(/Already editing a track this round/)).toBeInTheDocument();
  expect(within(dialog).getByRole("button", { name: "Pass unchanged" })).toBeInTheDocument();
  expect(
    within(dialog).getByText(
      /Passing ends this round for the track\. It goes on unchanged when the next round opens\. You cannot undo it\./,
    ),
  ).toBeInTheDocument();
  expect(
    within(dialog).queryByRole("button", { name: "Change fill-in flow" }),
  ).not.toBeInTheDocument();
});

// TODO(scenario): map "The empty fill-in dialog does not pass on Enter"
// after the owner approves the Gherkin.
it("opens the empty dialog on Cancel, not on Pass unchanged", async () => {
  setUrl("?demo=1&dialog=fillin&fillinFlow=host_appoints&fillinEmpty=1");
  render(<App />);
  const dialog = await screen.findByRole("dialog", {
    name: "Assign a fill-in",
  });
  const pass = await within(dialog).findByRole("button", {
    name: "Pass unchanged",
  });
  // The footer is replaced once the empty review loads; requery it.
  const cancel = within(dialog).getByRole("button", { name: "Cancel" });
  await waitFor(() => expect(cancel).toHaveFocus());
  expect(pass).not.toHaveFocus();
  // Nothing is passed until the host asks for it and confirms.
  expect(
    screen.queryByText("Track passed unchanged. The next round opens normally."),
  ).not.toBeInTheDocument();
});

it("asks before it passes a stranded track and can restore it", async () => {
  setUrl("?demo=1&dialog=fillin&fillinFlow=host_appoints&fillinEmpty=1");
  render(<App />);
  const dialog = await screen.findByRole("dialog", {
    name: "Assign a fill-in",
  });
  fireEvent.click(await within(dialog).findByRole("button", { name: "Pass unchanged" }));
  expect(await within(dialog).findByText(/Pass .* unchanged\?/)).toBeInTheDocument();
  expect(
    screen.queryByText("Track passed unchanged. The next round opens normally."),
  ).not.toBeInTheDocument();

  // Restore: keep the track open and return to the reasons.
  fireEvent.click(within(dialog).getByRole("button", { name: "Keep the track open" }));
  expect(within(dialog).queryByText(/Pass .* unchanged\?/)).not.toBeInTheDocument();
  expect(
    screen.queryByText("Track passed unchanged. The next round opens normally."),
  ).not.toBeInTheDocument();
  expect(within(dialog).getByText("No one can take this track now.")).toBeInTheDocument();
});
// scenario: A pass of a stranded track needs a confirm

it("passes a stranded track unchanged after the confirm", async () => {
  setUrl("?demo=1&dialog=fillin&fillinFlow=host_appoints&fillinEmpty=1");
  render(<App />);
  const dialog = await screen.findByRole("dialog", {
    name: "Assign a fill-in",
  });
  fireEvent.click(await within(dialog).findByRole("button", { name: "Pass unchanged" }));
  fireEvent.click(
    await within(dialog).findByRole("button", {
      name: "Pass the track unchanged",
    }),
  );
  expect(
    await screen.findByText("Track passed unchanged. The next round opens normally."),
  ).toBeInTheDocument();
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Assign a fill-in" })).not.toBeInTheDocument(),
  );
});

it("opens the same launcher from a stranded holder cell", async () => {
  setUrl("?demo=1&state=stranded&view=plan");
  render(<App />);
  const cells = await screen.findAllByRole("button", {
    name: /fill-in for R03 /i,
  });
  expect(cells).toHaveLength(2);
  fireEvent.click(cells[0]!);
  const dialog = await screen.findByRole("dialog", {
    name: "Assign a fill-in",
  });
  expect(within(dialog).getByText(/skipped after claim/)).toBeInTheDocument();
  expect(within(dialog).getByText("Round deadline")).toBeInTheDocument();
  expect(within(dialog).queryByLabelText("Track code")).not.toBeInTheDocument();
});

it("opens the launcher from an active gap cell", async () => {
  setUrl("?demo=1&state=stranded&view=plan");
  render(<App />);
  const cells = await screen.findAllByRole("button", {
    name: /fill-in for R03 /i,
  });
  fireEvent.click(cells[1]!);
  const dialog = await screen.findByRole("dialog", {
    name: "Assign a fill-in",
  });
  expect(within(dialog).getByText("No one is editing this track")).toBeInTheDocument();
  expect(within(dialog).queryByLabelText("Track code")).not.toBeInTheDocument();
});

it("keeps the plan edit and hides the fill-in on a draft cell", async () => {
  setUrl("?demo=1&state=flexible&view=plan");
  render(<App />);
  expect(
    await screen.findByRole("heading", { level: 1, name: "Schedule planner" }),
  ).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /Assign a fill-in/ })).not.toBeInTheDocument();
  expect(screen.getAllByRole("button", { name: /Edit R\d+ / }).length).toBeGreaterThan(0);
});

// scenario: The host uses a participant menu with a mouse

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
  await waitFor(() => expect(dialog.contains(document.activeElement)).toBe(true));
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
  fireEvent.click(within(dialog).getByRole("button", { name: "Move Tove down" }));
  expect(within(dialog).getByText("Tove moved to position 2 of 2.")).toBeInTheDocument();
});

it("marks the selected fill-in candidate with a check and text", async () => {
  setUrl("?demo=1&dialog=fillin&fillinFlow=auto_chain");
  render(<App />);
  const dialog = await screen.findByRole("dialog", { name: "Assign a fill-in" });
  fireEvent.click(await within(dialog).findByText("Choose another person"));
  fireEvent.click(await within(dialog).findByRole("button", { name: /Jules/ }));
  expect(within(dialog).getAllByText("Selected").length).toBeGreaterThan(0);
});

it("names a gap cell in the accessible name", async () => {
  setUrl("?demo=1&state=stranded&view=plan");
  render(<App />);
  expect(
    await screen.findByRole("button", {
      name: /Empty spot: assign a fill-in for R03 /,
    }),
  ).toBeInTheDocument();
});

it("does not open an edit from a draft gap cell", async () => {
  setUrl("?demo=1&state=flexible&view=plan");
  render(<App />);
  const gaps = await screen.findAllByText("Empty spot");
  fireEvent.click(gaps[0]!);
  expect(screen.queryByRole("dialog", { name: /Change who edits in Round \d+/ })).toBeNull();
});

describe("lifecycleState", () => {
  it("marks no step before the mission loads", () => {
    expect(lifecycleState(null)).toEqual(["next", "next", "next", "next"]);
  });

  it("maps setup, review, running, and reveal", async () => {
    const setup = await demoMissionControl("empty");
    expect(setup.event).toBeNull();
    expect(lifecycleState(setup)).toEqual(["current", "next", "next", "next"]);
    // Without a bot, the bot is the next step: Setup is not current yet.
    expect(lifecycleState(setup, false)).toEqual(["next", "next", "next", "next"]);
    const review = await demoMissionControl("flexible");
    expect(lifecycleState(review)).toEqual(["done", "done", "current", "next"]);
    const running = await demoMissionControl("default");
    expect(lifecycleState(running)).toEqual(["done", "done", "done", "next"]);
    const reveal = await demoMissionControl("reveal-ready");
    expect(lifecycleState(reveal)[3]).not.toBe("next");
  });
});
