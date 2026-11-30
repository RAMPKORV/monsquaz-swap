import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import App from "./App";
import { addFileForParticipant } from "./data/client";

// The demo client stays; only the host fallback fails or succeeds on command.
vi.mock("./data/client", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./data/client")>()),
  addFileForParticipant: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: vi.fn().mockResolvedValue(true),
  requestPermission: vi.fn().mockResolvedValue("granted"),
  sendNotification: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn().mockResolvedValue(null),
  save: vi.fn().mockResolvedValue(null),
}));

function setUrl(search: string) {
  window.history.pushState({}, "", `/${search}`);
}

beforeEach(() => {
  vi.mocked(addFileForParticipant).mockReset();
  window.sessionStorage.clear();
  window.history.pushState({}, "", "/?demo=1");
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

const added = {
  participantId: "284019376512385024",
  displayName: "Noor",
  trackCode: "SCZ7MH",
  round: 3,
  state: "submitted",
  dueAt: 1_795_820_400,
  submittedAt: 1_795_800_000,
  version: 2,
  lateAddedByHost: false,
};

describe("the host adds a file for a participant", () => {
  // scenario: The host add message states the deadline as a Discord timestamp
  // Proposed scenario (MSW-201, not mapped until the Gherkin is approved):
// The host adds a file for a participant after the deadline
  it("adds a file from the participant row and says who got it", async () => {
    vi.mocked(addFileForParticipant).mockResolvedValue(added);
    setUrl("?demo=1&view=people&turn=holding");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    fireEvent.click(screen.getAllByRole("button", { name: /Actions for/ })[0]!);
    fireEvent.click(
      screen.getByRole("menuitem", { name: /Add their file/ }),
    );
    expect(
      await screen.findByText("File added for Noor."),
    ).toBeInTheDocument();
    expect(addFileForParticipant).toHaveBeenCalledWith(
      expect.any(String),
      "284019376512385024",
      "demo-edit.it",
    );
  });
  // scenario: The host cannot add a file without a turn

  // Proposed scenario (MSW-201, not mapped until the Gherkin is approved):
// The host cannot add a file when the person has no turn
  it("disables the row action with a reason when there is no turn", async () => {
    setUrl("?demo=1&view=people&turn=none");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    fireEvent.click(screen.getAllByRole("button", { name: /Actions for/ })[0]!);
    const item = screen.getByRole("menuitem", { name: /Add their file/ });
    expect(item).toBeDisabled();
    expect(
      within(item).getByText("No turn to add a file to"),
    ).toBeInTheDocument();
    expect(addFileForParticipant).not.toHaveBeenCalled();
  });

  // Proposed scenario (MSW-201, not mapped until the Gherkin is approved):
// A second add of the same file is refused
  it("shows the refusal next to the row action", async () => {
    vi.mocked(addFileForParticipant).mockRejectedValue(
      "That file is already the current version.",
    );
    setUrl("?demo=1&view=people&turn=holding");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: /Participants/ });
    fireEvent.click(screen.getAllByRole("button", { name: /Actions for/ })[0]!);
    fireEvent.click(
      screen.getByRole("menuitem", { name: /Add their file/ }),
    );
    expect(
      await screen.findByRole("alert"),
    ).toHaveTextContent("That file is already the current version.");
  });
  // scenario: The host adds a late file and the round continues

  it("adds a file from the missed deadline card", async () => {
    vi.mocked(addFileForParticipant).mockResolvedValue({
      ...added,
      lateAddedByHost: true,
    });
    setUrl("?demo=1&view=mission&addFile=card");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    const button = screen.getByRole("button", { name: "Add their file…" });
    expect(button).toBeEnabled();
    fireEvent.click(button);
    expect(
      await screen.findByText(/File added for /),
    ).toBeInTheDocument();
  });

  it("keeps the reason in the card when the add is refused", async () => {
    vi.mocked(addFileForParticipant).mockRejectedValue(
      "That person has no turn to add a file to.",
    );
    setUrl("?demo=1&view=mission&addFile=card");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Night Shift Vol. 2" });
    fireEvent.click(screen.getByRole("button", { name: "Add their file…" }));
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "That person has no turn to add a file to.",
      ),
    );
  });
});
