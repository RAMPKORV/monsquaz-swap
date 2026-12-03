import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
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

async function openCreate() {
  setUrl("?demo=1&view=setup&state=empty&readiness=ready");
  render(<App />);
  await screen.findByRole("heading", { level: 1, name: "Event setup" });
}

function advanced() {
  return screen.getByText("Advanced", { selector: "summary" }).closest("details")!;
}

describe("One-step event setup", () => {
  // TODO(scenario): approve "The host creates an event from the defaults"
  // in ops.feature before this name is mapped.
  it("creates an event with a name, one review, and no other step", async () => {
    await openCreate();
    expect(screen.queryByRole("button", { name: "Continue" })).toBeNull();
    expect(screen.queryByRole("list", { name: "Setup steps" })).toBeNull();

    fireEvent.change(screen.getByLabelText("Event name"), {
      target: { value: "First Swap" },
    });
    const useDefaults = screen.getByRole("button", {
      name: "Review settings",
    });
    expect(useDefaults).toBeEnabled();
    fireEvent.click(useDefaults);

    expect(await screen.findByRole("heading", { level: 2, name: "Review" })).toBeInTheDocument();
    const consequence = screen.getByRole("region", {
      name: "What will happen",
    });
    expect(consequence).toHaveTextContent("Round 1");
    expect(consequence.textContent).toMatch(/lock/i);

    fireEvent.click(screen.getByRole("button", { name: "Create event" }));
    expect(await screen.findByText(/Preview: First Swap is ready/i)).toBeInTheDocument();
  });

  // scenario: The round count follows the number of people
  it("has no size presets and says that the rounds follow the people (D-117)", async () => {
    await openCreate();
    expect(screen.queryByRole("group", { name: "Event size" })).toBeNull();
    expect(screen.queryByRole("button", { name: /tracks each/ })).toBeNull();
    expect(
      screen.getByText(
        "The round count follows the number of people. Each person edits every other track once.",
      ),
    ).toBeVisible();
    // The optional host maximum stays and the line names it.
    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
    // I1: the field is an optional maximum that counts every round.
    const maximum = screen.getByLabelText("Maximum rounds (optional)");
    expect(maximum).toHaveValue(null);
    fireEvent.change(maximum, { target: { value: "7" } });
    expect(
      screen.getByText("The round count follows the number of people, up to 7 rounds."),
    ).toBeVisible();
  });

  it("keeps every setup field behind Advanced", async () => {
    await openCreate();
    expect(screen.queryByLabelText("Maximum rounds (optional)")).not.toBeVisible();
    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));

    for (const field of [
      "Maximum rounds (optional)",
      "Participation",
      "Schedule visibility",
      "Fill-in flow",
      "Round window",
      "Final round length",
      "Group suggestion",
      "Rotation",
    ]) {
      expect(within(advanced()).getByLabelText(field)).toBeInTheDocument();
    }
    // R1 #4: the mode choice sits outside Advanced, after the name.
    expect(within(advanced()).queryByRole("radio", { name: /^Rounds/ })).toBeNull();

    fireEvent.click(screen.getByRole("radio", { name: /^Queue/ }));
    // D-122: no expected-tracks number.
    expect(screen.queryByLabelText("Expected tracks")).toBeNull();
    expect(screen.getByLabelText("Claim cap")).toBeInTheDocument();
    expect(screen.getByLabelText("Release time")).toBeInTheDocument();
    // D-117/D-118: no pack type, quiet hours, late-seed, expiry, or re-offer control.
    for (const gone of [
      "Starter pack type",
      "Quiet hours start",
      "Accept late seeds",
      "Expiry protection",
      "Re-offer after expiry",
    ]) {
      expect(screen.queryByLabelText(gone)).toBeNull();
    }
    expect(screen.getByText(/the same person gets it again only as a last resort/)).toBeVisible();
  });

  it("still refuses a length below the planned rounds", async () => {
    setUrl("?demo=1&view=setup&state=empty&setupProblem=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const message = "The event already has 7 rounds. A lower maximum would drop a planned round.";
    fireEvent.change(screen.getByLabelText("Event name"), {
      target: { value: "Winter Swap" },
    });
    const useDefaults = screen.getByRole("button", {
      name: "Review settings",
    });
    expect(useDefaults).toBeDisabled();
    expect(useDefaults).toHaveAccessibleDescription(message);
    expect(screen.getAllByText(message).length).toBeGreaterThan(0);
    expect(screen.getAllByText(message)[0]).toBeVisible();
    expect(screen.getByLabelText("Maximum rounds (optional)")).toHaveAttribute(
      "aria-invalid",
      "true",
    );
  });
});
