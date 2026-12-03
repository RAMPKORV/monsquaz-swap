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

describe("the mode choice on the create path (R1 #4)", () => {
  // scenario: The host chooses Rounds or Queue right after the name
  it("shows Rounds and Queue second, outside Advanced", async () => {
    setUrl("?demo=1&view=setup&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const modes = screen.getAllByRole("radiogroup", { name: "Event mode" });
    // One choice, and it is not inside the closed Advanced disclosure.
    expect(modes).toHaveLength(1);
    expect(modes[0]!.closest("details")).toBeNull();
    expect(screen.getByText("How do tracks move?")).toBeVisible();
    const queue = within(modes[0]!).getByRole("radio", { name: /Queue/ });
    fireEvent.click(queue);
    expect(queue).toBeChecked();
  });

  // R2 S14: native radios give one tab stop and arrow keys in every browser.
  // scenario: The mode choice is one radio group
  it("uses one native radio group for the mode", async () => {
    setUrl("?demo=1&view=setup&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    const radios = within(screen.getByRole("radiogroup", { name: "Event mode" })).getAllByRole(
      "radio",
    );
    expect(radios).toHaveLength(2);
    for (const radio of radios) {
      expect(radio.tagName).toBe("INPUT");
      expect(radio).toHaveAttribute("name", "event-mode");
    }
    expect(radios.filter((radio) => (radio as HTMLInputElement).checked)).toHaveLength(1);
  });
});

describe("the open schedule and groups copy", () => {
  // scenario: The open schedule says that it turns off anonymity
  it("says that the open schedule turns off anonymity between participants (D-114)", async () => {
    setUrl("?demo=1&view=setup&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
    fireEvent.change(screen.getByLabelText("Schedule visibility"), {
      target: { value: "Open" },
    });
    expect(screen.getByLabelText("Schedule visibility")).toHaveAccessibleDescription(
      "This turns off anonymity between participants: people can work out who made what.",
    );
  });

  it("says why groups exist where they first appear (D-115)", async () => {
    setUrl("?demo=1&view=setup&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
    expect(
      screen.getByText(
        "Groups decide who gets each track during a stretch of rounds. They limit how far a track travels only when you set a maximum round count.",
      ),
    ).toBeInTheDocument();
  });
});

describe("the final round length (D-118)", () => {
  // scenario: The host sets a longer final round
  it("shows the final round length beside the round window in rounds mode only", async () => {
    setUrl("?demo=1&view=setup&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByText("Advanced timing", { selector: "summary" }));
    const field = screen.getByLabelText("Final round length");
    expect(field).toHaveValue(
      Number((screen.getByLabelText("Round window") as HTMLInputElement).value),
    );
    fireEvent.change(field, { target: { value: "48" } });
    expect(field).toHaveValue(48);
    fireEvent.click(screen.getByRole("radio", { name: /^Queue/ }));
    expect(screen.queryByLabelText("Final round length")).toBeNull();
  });

  // R2 M6: the final round follows the round window until the host edits it,
  // and the review shows the final round.
  // scenario: The final round follows the round window
  it("follows the round window by default and shows it in the review", async () => {
    setUrl("?demo=1&view=setup&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.change(screen.getByLabelText("Event name"), { target: { value: "Long Swap" } });
    fireEvent.click(screen.getByText("Advanced", { selector: "summary" }));
    fireEvent.change(screen.getByLabelText("Round window"), { target: { value: "72" } });
    fireEvent.click(screen.getByText("Advanced timing", { selector: "summary" }));
    expect(screen.getByLabelText("Final round length")).toHaveValue(72);
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    const review = await screen.findByRole("region", { name: "What will happen" });
    expect(within(review).getByText("Final round").nextElementSibling).toHaveTextContent(
      "72 hours",
    );
  });
});

describe("more time and the auto-skip (D-117, D-118)", () => {
  // scenario: The host chooses how more time and missed turns are handled
  it("asks the host by default and keeps the auto-skip off", async () => {
    setUrl("?demo=1&view=setup&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.click(screen.getByText("Advanced timing", { selector: "summary" }));
    const policy = screen.getByLabelText("More time");
    expect(policy).toHaveValue("ask_host");
    fireEvent.change(policy, { target: { value: "auto_first_six_hours" } });
    expect(policy).toHaveValue("auto_first_six_hours");
    const skip = screen.getByRole("switch", { name: "Skip a missed turn by itself" });
    expect(skip).toHaveAttribute("aria-checked", "false");
    expect(skip).toHaveAccessibleDescription(
      "This is the only time the app moves a track without you.",
    );
    expect(screen.queryByLabelText("Skip a missed turn after")).toBeNull();
    fireEvent.click(skip);
    const hours = screen.getByLabelText("Skip a missed turn after");
    expect(hours).toHaveValue(24);
    fireEvent.change(hours, { target: { value: "12" } });
    expect(hours).toHaveValue(12);
  });
});
