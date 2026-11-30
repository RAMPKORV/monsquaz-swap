import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import App from "./App";
import { uploadPack } from "./data/client";

// The pack upload fails in these tests; the rest of the client stays the demo
// client. MSW-203.
vi.mock("./data/client", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./data/client")>()),
  uploadPack: vi.fn(),
}));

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

function count(text: string, needle: string): number {
  return text.split(needle).length - 1;
}

async function uploadFailingWith(error: unknown) {
  vi.mocked(uploadPack).mockRejectedValue(error);
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: /Upload the starter pack/ }),
  );
  // The toast host is also role="alert" and renders before the banner does,
  // so find the banner by its code line instead.
  const meta = await screen.findByText(/^Error code/);
  const banner = meta.closest('[role="alert"]');
  if (!banner) {
    throw new Error("the pack error banner did not render");
  }
  return banner as HTMLElement;
}

beforeEach(() => {
  vi.mocked(uploadPack).mockReset();
  window.sessionStorage.clear();
  window.history.pushState({}, "", "/?demo=1&state=seed-setup&view=mission");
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

describe("starter pack upload errors", () => {
  it("shows the cause once and no repeated heading", async () => {
    const alert = await uploadFailingWith(
      "MSW-PACK-001: The file is 24.0 MB and the limit is 20.0 MB, so choose a smaller one.",
    );
    const text = alert.textContent ?? "";
    expect(count(text, "The file is 24.0 MB")).toBe(1);
    expect(count(text, "could not be uploaded")).toBe(0);
    expect(alert).toHaveTextContent("MSW-PACK-001");
  });

  it("shows a locked pack cause without the different-file hint", async () => {
    const alert = await uploadFailingWith(
      "MSW-PACK-005: The starter pack locked on 14 Nov, 23:13 when Round 1 opened, and this event keeps it, so use a new event to change it.",
    );
    expect(alert).toHaveTextContent("The starter pack locked on 14 Nov, 23:13");
    expect(alert).toHaveTextContent("MSW-PACK-005");
    expect(alert.textContent).not.toContain("choose a different file");
    expect(alert.textContent).not.toContain("Try again");
  });

  it("keeps the text of a string thrown by the command", async () => {
    const alert = await uploadFailingWith("The dialog was refused.");
    expect(alert).toHaveTextContent("The dialog was refused.");
    expect(alert.textContent).not.toContain("could not be uploaded");
  });
});

describe("starter pack picker", () => {
  async function chosenExtensions(packType?: string) {
    vi.mocked(openDialog).mockClear();
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {},
      configurable: true,
    });
    try {
      const type = packType ? `&packType=${encodeURIComponent(packType)}` : "";
      window.history.pushState(
        {},
        "",
        `/?demo=1&state=seed-setup&view=mission${type}`,
      );
      render(<App />);
      fireEvent.click(
        await screen.findByRole("button", { name: /^Upload the / }),
      );
      const options = vi.mocked(openDialog).mock.calls[0][0] as {
        filters: { extensions: string[] }[];
      };
      return options.filters[0].extensions;
    } finally {
      delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    }
  }
  // scenario: The pack picker offers a zip and one module for a template pack

  it("offers a zip or one module for the starter pack", async () => {
    const extensions = await chosenExtensions();
    expect(extensions).toContain("zip");
    expect(extensions).toContain("mod");
    expect(extensions).not.toContain("7z");
    expect(extensions).not.toContain("rar");
    expect(extensions).not.toContain("mp3");
  });
  // scenario: The pack picker offers one zip for a samples-only pack

  it("offers only a zip for the samples-only pack", async () => {
    expect(await chosenExtensions("Samples only")).toEqual(["zip"]);
  });
  // scenario: The pack picker offers a module and an audio track for a reference pack

  it("offers a module or an audio track for the reference track", async () => {
    const extensions = await chosenExtensions("Reference track");
    expect(extensions).toContain("mod");
    expect(extensions).toContain("mp3");
    expect(extensions).not.toContain("zip");
  });
});
