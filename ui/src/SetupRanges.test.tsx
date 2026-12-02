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
  fireEvent.change(screen.getByLabelText("Event name"), {
    target: { value: "First Swap" },
  });
  fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
}

/** MSW-276: an impossible plan is refused at its field, not stated as fact. */
describe("Setup refuses an impossible plan", () => {
  // TODO(scenario): write "The setup refuses a round count outside the allowed range"
  // in the scratchpad for approval before mapping it.
  it("refuses 0 editing rounds", async () => {
    await openCreate();
    fireEvent.change(screen.getByLabelText("Editing rounds"), {
      target: { value: "0" },
    });
    expect((await screen.findAllByText("Enter 1 to 20 editing rounds."))[0]).toBeVisible();
    expect(screen.getByRole("button", { name: "Review settings" })).toBeDisabled();
    expect(screen.queryByText(/· 0 editing rounds/)).toBeNull();
  });

  it("refuses -1 editing rounds", async () => {
    await openCreate();
    fireEvent.change(screen.getByLabelText("Editing rounds"), {
      target: { value: "-1" },
    });
    expect((await screen.findAllByText("Enter 1 to 20 editing rounds."))[0]).toBeVisible();
    expect(screen.getByRole("button", { name: "Review settings" })).toBeDisabled();
    expect(screen.queryByText(/-1 editing rounds/)).toBeNull();
  });

  it("refuses 999 editing rounds", async () => {
    await openCreate();
    fireEvent.change(screen.getByLabelText("Editing rounds"), {
      target: { value: "999" },
    });
    expect((await screen.findAllByText("Enter 1 to 20 editing rounds."))[0]).toBeVisible();
    expect(screen.getByRole("button", { name: "Review settings" })).toBeDisabled();
    expect(screen.queryByText(/1000 rounds/)).toBeNull();
  });

  it("refuses an impossible count at Review", async () => {
    setUrl("?demo=1&view=setup&state=lock-ready&step=review");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(
      within(screen.getByRole("list", { name: "Setup steps" })).getByRole("button", {
        name: /Basics/,
      }),
    );
    fireEvent.change(await screen.findByLabelText(/^Editing rounds/), {
      target: { value: "999" },
    });
    expect((await screen.findAllByText("Enter 1 to 11 editing rounds."))[0]).toBeVisible();
    fireEvent.click(
      within(screen.getByRole("list", { name: "Setup steps" })).getByRole("button", {
        name: /^Review/,
      }),
    );
    expect(screen.queryByText(/1000 rounds/)).toBeNull();
    expect(screen.getByRole("button", { name: "Save changes" })).toBeDisabled();
  });

  it("refuses a claim cap above the allowed range", async () => {
    await openCreate();
    fireEvent.click(screen.getByRole("radio", { name: /^Queue/ }));
    fireEvent.change(screen.getByLabelText("Claim cap"), {
      target: { value: "999" },
    });
    expect((await screen.findAllByText("Enter a claim cap from 1 to 40."))[0]).toBeVisible();
    expect(screen.getByRole("button", { name: "Review settings" })).toBeDisabled();
    expect(screen.queryByText(/at most 999 tracks/)).toBeNull();
  });

  it("says one round where the count is one", async () => {
    await openCreate();
    fireEvent.click(screen.getByRole("button", { name: "Small · 3 tracks each" }));
    fireEvent.change(screen.getByLabelText("Editing rounds"), {
      target: { value: "1" },
    });
    expect(
      screen.getByText(/^2 rounds · 1 editing round · each person edits at most/),
    ).toBeVisible();
  });
});
