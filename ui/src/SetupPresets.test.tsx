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
  return screen
    .getByText("Advanced", { selector: "summary" })
    .closest("details")!;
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

    expect(
      await screen.findByRole("heading", { level: 2, name: "Review" }),
    ).toBeInTheDocument();
    const consequence = screen.getByRole("region", {
      name: "What will happen",
    });
    expect(consequence).toHaveTextContent("Seed round");
    expect(consequence.textContent).toMatch(/lock/i);

    fireEvent.click(screen.getByRole("button", { name: "Create event" }));
    expect(
      await screen.findByText(/Preview: First Swap is ready/i),
    ).toBeInTheDocument();
  });

  // TODO(scenario): approve "A size preset sets the shape of the event".
  it("shows the derived summary of a preset", async () => {
    await openCreate();
    fireEvent.click(
      screen.getByRole("button", { name: "Small · 3 tracks each" }),
    );
    expect(
      screen.getByText("4 rounds · 3 editing rounds · each person edits at most 3 tracks"),
    ).toBeVisible();

    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
    expect(screen.getByLabelText("Editing rounds")).toHaveValue(3);
    expect(
      screen.getByRole("button", { name: "Small · 3 tracks each" }),
    ).toHaveAttribute("aria-pressed", "true");
  });

  // TODO(scenario): approve "A changed preset value shows the override count".
  it("shows Custom, 1 changed after one preset value changes", async () => {
    await openCreate();
    fireEvent.click(
      screen.getByRole("button", { name: "Medium · 7 tracks each" }),
    );
    expect(
      screen.getByText("8 rounds · 7 editing rounds · each person edits at most 7 tracks"),
    ).toBeVisible();
    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
    fireEvent.change(screen.getByLabelText("Editing rounds"), {
      target: { value: "6" },
    });
    expect(
      screen.getByText("Custom, 1 changed · editing rounds"),
    ).toBeVisible();
    expect(
      screen.getByRole("button", { name: "Medium · 7 tracks each" }),
    ).toHaveAttribute("aria-pressed", "false");
  });

  it("keeps every setup field behind Advanced", async () => {
    await openCreate();
    expect(screen.queryByLabelText("Editing rounds")).not.toBeVisible();
    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));

    for (const field of [
      "Editing rounds",
      "Participation",
      "Schedule visibility",
      "Fill-in flow",
      "Round window",
      "Quiet hours start",
      "Quiet hours end",
      "Starter pack type",
      "Group suggestion",
      "Rotation",
    ]) {
      expect(within(advanced()).getByLabelText(field)).toBeInTheDocument();
    }
    expect(
      within(advanced()).getByRole("radio", { name: /^Rounds/ }),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("radio", { name: /^Queue/ }));
    expect(screen.getByLabelText("Expected tracks")).toBeInTheDocument();
    expect(screen.getByLabelText("Claim cap")).toBeInTheDocument();
    expect(screen.getByLabelText("Release time")).toBeInTheDocument();
    expect(screen.getByLabelText("Expiry protection")).toBeInTheDocument();
  });

  it("still refuses a length below the planned rounds", async () => {
    setUrl("?demo=1&view=setup&state=empty&setupProblem=1");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const message =
      "The event already has 6 editing rounds. A shorter length would drop a planned round.";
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
    expect(screen.getByLabelText("Editing rounds")).toHaveAttribute(
      "aria-invalid",
      "true",
    );
  });
});
