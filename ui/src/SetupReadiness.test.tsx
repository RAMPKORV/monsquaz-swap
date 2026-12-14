import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import App from "./App";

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

function readinessList() {
  return screen.getByRole("list", { name: "Readiness check" });
}

/** Fill the new-event draft so that Create event is the live primary. */
async function createEventAtReview(readiness: "blocked" | "channels" | "ready") {
  setUrl(`?demo=1&view=setup&state=empty&readiness=${readiness}`);
  render(<App />);
  await screen.findByRole("heading", { level: 1, name: "Event setup" });
  fireEvent.change(screen.getByLabelText("Event name"), {
    target: { value: "Winter Swap" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
}

describe("Setup Review readiness", () => {
  // scenario: The setup review blocks an event that the bot cannot announce
  it("blocks Create event when the bot is not connected", async () => {
    await createEventAtReview("blocked");

    const list = readinessList();
    expect(within(list).getByText("Bot")).toBeInTheDocument();
    expect(within(list).getByText("No bot key")).toBeInTheDocument();
    expect(within(list).getByRole("button", { name: "Connect the bot" })).toBeInTheDocument();

    const create = screen.getByRole("button", { name: "Create event" });
    expect(create).toBeDisabled();
    expect(create).toHaveAccessibleDescription("Connect the bot before you create the event.");
    expect(create).not.toHaveAccessibleDescription(/pack/i);

    // The way out sits beside the dead button, not only below the fold.
    const beside = within(create.closest(".wizard-actions__submit") as HTMLElement).getByRole(
      "button",
      { name: "Connect the bot" },
    );
    expect(beside).toBeInTheDocument();
  });
  // scenario: The setup review blocks an event without a server and channels

  it("blocks Create event when the server or a channel is not chosen", async () => {
    await createEventAtReview("channels");

    const list = readinessList();
    expect(within(list).getByText("Connected")).toBeInTheDocument();
    expect(within(list).getByText("No server or channels chosen")).toBeInTheDocument();

    const create = screen.getByRole("button", { name: "Create event" });
    expect(create).toBeDisabled();
    expect(create).toHaveAccessibleDescription(
      "Choose the server and both channels before you create the event.",
    );
    expect(create).not.toHaveAccessibleDescription(/pack/i);
  });

  it("allows Create event when the bot, server, and channels are ready", async () => {
    await createEventAtReview("ready");

    const list = readinessList();
    expect(within(list).getByText("Connected")).toBeInTheDocument();
    expect(within(list).getByText(/The Night Shift/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Create event" })).toBeEnabled();
  });
  // scenario: The starter pack row is information, not a gate

  it("shows the starter pack upload that starts a round", async () => {
    setUrl("?demo=1&view=setup&step=review&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });

    const list = readinessList();
    expect(
      within(list).getByText(
        "Optional. Upload it before you open Round 1, or people start from nothing. The bot posts it in the announcement channel.",
      ),
    ).toBeInTheDocument();
    // R1 #14: the link names the action, and it opens the upload itself.
    const upload = within(list).getByRole("button", { name: "Upload the starter pack" });
    expect(upload).toBeEnabled();
    // Information, not a gate: neutral tone, no disabled control, and the
    // upload happens after the event exists.
    const item = within(list).getByText("Starter pack").closest("li")!;
    expect(item.className).toContain("readiness-item--note");
    expect(item.className).not.toContain("readiness-item--blocked");
    const buttons = within(item).queryAllByRole("button") as HTMLButtonElement[];
    expect(buttons.every((button) => !button.disabled)).toBe(true);
    expect(screen.getByRole("button", { name: "Save changes" })).toBeEnabled();
    fireEvent.click(upload);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    // The demo build has no file picker: the card uploads the demo pack.
    await waitFor(() =>
      expect(document.getElementById("starter-pack-title")?.closest("section")).toHaveTextContent(
        /demo-pack|The starter pack is uploaded/,
      ),
    );
  });
  it("says in Draft that people can already join", async () => {
    setUrl("?demo=1&view=setup&step=review&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const item = within(readinessList()).getByText("Joining").closest("li")!;
    expect(item).toHaveTextContent(/People who join now hear from the bot when Round 1 opens\./);
    expect(within(item).getByRole("button", { name: "Post the join message" })).toBeEnabled();
  });
  // TODO(scenario): map "The join post waits for the bot" after approval.
  it("offers the join post only after the bot and channels are ready", async () => {
    setUrl("?demo=1&view=setup&step=review&state=seed-setup&readiness=blocked");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const item = within(readinessList()).getByText("Joining").closest("li")!;
    expect(within(item).queryByRole("button", { name: "Post the join message" })).toBeNull();
    expect(item).toHaveTextContent(/Post the join message after the bot and channels are ready\./);
  });
  // scenario: A new event adds the pack after it is created

  it("says joining for a queue event with no pack", async () => {
    setUrl("?demo=1&view=setup&step=review&state=seed-setup&mode=Queue");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });

    const list = readinessList();
    expect(
      within(list).getByText(
        "Optional. Upload it before you open joining, or people start from nothing. The bot posts it in the announcement channel.",
      ),
    ).toBeInTheDocument();
    expect(within(list).queryByText(/Round 1/)).toBeNull();
  });

  it("says the pack is added after a new event is created", async () => {
    setUrl("?demo=1&view=setup&state=empty&readiness=ready");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });

    fireEvent.change(screen.getByLabelText("Event name"), {
      target: { value: "Winter Swap" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));

    const list = readinessList();
    expect(
      within(list).getByText("Optional. You can add it after you create the event."),
    ).toBeInTheDocument();
    expect(within(list).queryByRole("button", { name: "Upload the starter pack" })).toBeNull();
    const item = within(list).getByText("Starter pack").closest("li")!;
    expect(item.className).toContain("readiness-item--note");
    expect(item.className).not.toContain("readiness-item--blocked");
    expect(screen.getByRole("button", { name: "Create event" })).toBeEnabled();
  });

  it("keeps the pack optional when the event has none (D-117)", async () => {
    setUrl("?demo=1&view=setup&step=review&state=seed-setup&packType=None");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });

    const item = within(readinessList()).getByText("Starter pack").closest("li")!;
    expect(item).toHaveTextContent(/Optional\./);
    expect(item.className).not.toContain("readiness-item--blocked");
    expect(screen.getByRole("button", { name: "Save changes" })).toBeEnabled();
  });
});

describe("First run readiness", () => {
  // scenario: The first-run card follows the missing setup step
  it("gives the channel step its own action and does not offer Start setup", async () => {
    setUrl("?demo=1&state=empty&readiness=channels");
    render(<App />);
    await screen.findByRole("heading", {
      level: 1,
      name: "Set up Monsquaz Swap",
    });

    expect(
      screen.getAllByRole("button", { name: "Choose the server and channels" }).length,
    ).toBeGreaterThan(0);
    expect(screen.queryByRole("button", { name: "Start setup" })).not.toBeInTheDocument();
  });

  it("offers Start setup only when the server and channels are ready", async () => {
    setUrl("?demo=1&state=empty&readiness=ready");
    render(<App />);
    await screen.findByRole("heading", {
      level: 1,
      name: "Set up Monsquaz Swap",
    });

    expect(screen.getByRole("button", { name: "Start setup" })).toBeInTheDocument();
  });
});

describe("First run order", () => {
  function stepStates() {
    return Array.from(document.querySelectorAll(".setup-steps li")).map((item) =>
      item.getAttribute("data-state"),
    );
  }

  function stepActions() {
    return Array.from(document.querySelectorAll(".setup-steps li")).flatMap((item) =>
      Array.from(item.querySelectorAll("button")).map((button) => button.textContent),
    );
  }

  it("makes the bot the only live step until it is connected", async () => {
    setUrl("?demo=1&state=empty&readiness=blocked");
    render(<App />);
    await screen.findByRole("heading", {
      level: 1,
      name: "Set up Monsquaz Swap",
    });

    expect(stepStates()).toEqual(["current", "next", "next"]);
    expect(stepActions()).toEqual([]);
    const primary = screen.getByRole("button", { name: "Connect the bot" });
    expect(primary).toBeInTheDocument();
    // The note names the step after the primary action.
    expect(screen.getByText(/then choose the server and channels/i)).toBeInTheDocument();
  });

  it("agrees the next action is the channels when the bot is connected", async () => {
    setUrl("?demo=1&state=empty&readiness=channels");
    render(<App />);
    await screen.findByRole("heading", {
      level: 1,
      name: "Set up Monsquaz Swap",
    });

    expect(stepStates()).toEqual(["done", "current", "next"]);
    expect(stepActions()).toEqual([]);
    expect(screen.getByText(/then choose the event shape/i)).toBeInTheDocument();
    expect(screen.queryByText(/then choose the server and channels/i)).not.toBeInTheDocument();
  });

  it("makes setup the live step only when the bot and channels are ready", async () => {
    setUrl("?demo=1&state=empty&readiness=ready");
    render(<App />);
    await screen.findByRole("heading", {
      level: 1,
      name: "Set up Monsquaz Swap",
    });

    expect(stepStates()).toEqual(["done", "done", "current"]);
    expect(stepActions()).toEqual([]);
    expect(screen.getByText(/choose the event name and shape/i)).toBeInTheDocument();
  });

  it("keeps every step without a live action explained", async () => {
    setUrl("?demo=1&state=empty&readiness=blocked");
    render(<App />);
    await screen.findByRole("heading", {
      level: 1,
      name: "Set up Monsquaz Swap",
    });

    for (const item of document.querySelectorAll(".setup-steps li")) {
      expect(item.querySelector("button")).toBeNull();
      expect(item.textContent?.trim().length ?? 0).toBeGreaterThan(0);
    }
  });
});

describe("Setup consistency", () => {
  it("shows the draft status as plain text, not a control", async () => {
    setUrl("?demo=1&view=setup&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });

    const status = screen.getByText("New event draft");
    expect(status.closest("button")).toBeNull();
    expect(status.closest(".status-chip")).toBeNull();
  });

  it("uses one numbering scale for the first-run steps", async () => {
    setUrl("?demo=1&state=empty&readiness=blocked");
    render(<App />);
    await screen.findByRole("heading", {
      level: 1,
      name: "Set up Monsquaz Swap",
    });

    const numbers = Array.from(document.querySelectorAll(".setup-steps__index")).map(
      (element) => element.textContent,
    );
    expect(numbers).toEqual(["1", "2", "3"]);
  });

  it("leaves the maximum rounds empty by default (I1)", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });

    const maximum = screen.getByLabelText("Maximum rounds (optional)");
    expect(maximum).toHaveValue(null);
    expect(maximum).toHaveAttribute("placeholder", "Follows the participants");
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    expect(screen.getByText("One per track, set when you close Round 1")).toBeInTheDocument();
    expect(screen.queryByText(/Automatic:/)).toBeNull();
  });

  it("shows the release time in 24-hour form and rejects 12-hour input", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup&mode=Queue&focus=queue-settings");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });

    const release = screen.getByLabelText("Release time");
    expect(release).toHaveValue("18:00");
    expect(release).toHaveAttribute("type", "text");

    fireEvent.change(release, { target: { value: "6:00 PM" } });
    expect(screen.getAllByText("Use a 24-hour time, for example 18:00.").length).toBeGreaterThan(0);
    expect(screen.getByRole("button", { name: "Review settings" })).toBeDisabled();

    fireEvent.change(release, { target: { value: "19:30" } });
    expect(screen.getByRole("button", { name: "Review settings" })).toBeEnabled();
  });

  it("shows the locked release time in 24-hour form", async () => {
    setUrl("?demo=1&view=setup&state=queue&step=review");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });

    // D-122: a locked event shows the same field, read-only.
    const release = screen.getByLabelText("Release time");
    expect(release).toHaveValue("18:00");
    expect(release).toBeDisabled();
    expect(screen.queryByText(/AM|PM/)).not.toBeInTheDocument();
  });

  it("names the claim reminder failure one way", async () => {
    setUrl("?demo=1&view=setup&state=seed-setup&mode=Queue&queueInvalid=1&step=review");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });

    const sentence = "The claim reminder must be before the end of the 24-hour claim window.";
    expect(screen.getAllByText(sentence).length).toBeGreaterThan(0);
    expect(screen.queryByText(/Set the claim reminder/)).toBeNull();
    expect(screen.getByRole("button", { name: "Save changes" })).toBeDisabled();
  });
});
