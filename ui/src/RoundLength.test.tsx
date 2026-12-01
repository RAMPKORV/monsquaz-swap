import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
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
  setUrl("?demo=1&view=setup");
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    value: (query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }),
  });
});

describe("round length after the lock (MSW-114)", () => {
  it("shows the bound and the round where the length starts", async () => {
    render(<App />);
    const field = await screen.findByLabelText("Round window");
    expect(field).toBeEnabled();
    expect(field).toHaveAttribute("min", "24");
    expect(field).toHaveAttribute("max", "336");
    expect(document.getElementById("locked-round-help")).toHaveTextContent(
      "The shortest is 24 hours: the claim window.",
    );
    expect(screen.getByText(/applies from Round \d+ onward/)).toBeInTheDocument();
  });

  it("asks for the reason from a short list, with no reason preselected", async () => {
    render(<App />);
    const reason = await screen.findByLabelText("Why the length changes");
    expect(reason).toBeVisible();
    expect(reason).toHaveValue("");
    const options = reason.querySelectorAll("option");
    expect(Array.from(options).map((option) => option.textContent)).toEqual([
      // No reason is pre-selected: the host chooses one before the save.
      "Choose a reason",
      "The round was too short",
      "A holiday",
      "The group needs time",
      "Other",
    ]);
  });

  it("keeps the control with its reason when no round can change", async () => {
    setUrl("?demo=1&view=setup&roundLengthLocked=1");
    render(<App />);
    const field = await screen.findByLabelText("Round window");
    expect(field).toBeDisabled();
    expect(document.getElementById("locked-round-help")).toHaveTextContent(
      "Every round is open or closed, so the round length stays.",
    );
    expect(
      screen.queryByLabelText("Why the length changes"),
    ).not.toBeInTheDocument();
  });

  it("saves the length with the reason the host picked", async () => {
    render(<App />);
    const field = await screen.findByLabelText("Round window");
    fireEvent.change(field, { target: { value: "36" } });
    fireEvent.change(screen.getByLabelText("Why the length changes"), {
      target: { value: "holiday" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    expect(await screen.findByText("Settings saved.")).toBeInTheDocument();
  });
});
