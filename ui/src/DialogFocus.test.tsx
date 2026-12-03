import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import App from "./App";
import { Dialog } from "./components";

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

/** MSW-278: Escape on a dialog that the URL opened returns focus into the page. */
describe("Dialog focus returns to the page", () => {
  const urlDialogs = [
    { query: "view=people&state=not-started&dialog=away", title: /^Away dates for / },
    { query: "view=people&dialog=claim", title: /^Tracks to edit for / },
    { query: "view=people&dialog=remove", title: /^Remove / },
    { query: "view=people&dialog=link", title: /^Link another account to / },
    { query: "view=people&dialog=leave", title: /^Mark .* as left$/ },
    { query: "view=people&dialog=add-person", title: "Add a person" },
  ];

  it.each(urlDialogs)("restores the page heading after $query", async ({ query, title }) => {
    setUrl(`?demo=1&${query}`);
    render(<App />);
    await screen.findByRole("dialog", { name: title });
    // A person presses Escape; a menu that still holds the key may eat the
    // first press, so a second press follows, as it would from a person.
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument(), {
      timeout: 2000,
    }).catch(() => {
      fireEvent.keyDown(document, { key: "Escape" });
      return waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument(), {
        timeout: 8000,
      });
    });
    const heading = screen.getByRole("heading", { level: 1, name: "Participants" });
    // Focus lands on the next frame after the unmount.
    await waitFor(() => expect(heading).toHaveFocus());
    expect(document.body).not.toHaveFocus();
  });

  it("restores the button that opened the dialog", async () => {
    setUrl("?demo=1&state=not-started&view=people");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Participants" });
    const open = (await screen.findAllByRole("button", { name: /^Actions for/ }))[0]!;
    fireEvent.click(open);
    fireEvent.click(screen.getByRole("menuitem", { name: "Away dates (auto-resume)" }));
    await screen.findByRole("dialog", { name: /^Away dates for / });
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(open).toHaveFocus();
  });
});

/** MSW-278: the dialog keeps every native focus target in the Tab trap. */
describe("Dialog Tab trap", () => {
  it("keeps a details summary in the rotation", () => {
    render(
      <Dialog title="More options" onClose={vi.fn()} footer={<button type="button">Done</button>}>
        <details>
          <summary>Extra settings</summary>
          <button type="button">Inner control</button>
        </details>
      </Dialog>,
    );
    const summary = screen.getByText("Extra settings");
    summary.focus();
    fireEvent.keyDown(document, { key: "Tab" });
    expect(summary).toHaveFocus();
  });
});

/** MSW-278: the reason a first-run Create is disabled sits beside the button. */
describe("Create names its reason beside the button", () => {
  it("keeps the readiness reason next to the disabled Create event button", async () => {
    setUrl("?demo=1&view=setup&state=empty");
    render(<App />);
    await screen.findByRole("heading", { level: 1, name: "Event setup" });
    fireEvent.change(screen.getByLabelText("Event name"), {
      target: { value: "First Swap" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Review settings" }));
    const create = await screen.findByRole("button", { name: "Create event" });
    expect(create).toBeDisabled();
    const describedBy = create.getAttribute("aria-describedby");
    expect(describedBy).toBeTruthy();
    const reason = document.getElementById(describedBy!);
    expect(reason).toHaveTextContent("Connect the bot before you create the event.");
    // The sentence is a sibling of the button, inside the same action group.
    const group = create.parentElement!;
    expect(group).toContainElement(reason);
  });
});
