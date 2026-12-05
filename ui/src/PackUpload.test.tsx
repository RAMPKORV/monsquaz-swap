import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import App from "./App";
import { loadMissionControl, uploadPack } from "./data/client";

// The pack upload fails in these tests; the rest of the client stays the demo
// client. MSW-203.
vi.mock("./data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("./data/client")>();
  return {
    ...original,
    loadMissionControl: vi.fn(original.loadMissionControl),
    uploadPack: vi.fn(),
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

function count(text: string, needle: string): number {
  return text.split(needle).length - 1;
}

async function uploadFailingWith(error: unknown) {
  vi.mocked(uploadPack).mockRejectedValue(error);
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /Upload a starter pack/ }));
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
      "MSW-PACK-001: The file is 24 MB and the limit is 20 MB, so choose a smaller one.",
    );
    const text = alert.textContent ?? "";
    expect(count(text, "The file is 24 MB")).toBe(1);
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
      window.history.pushState({}, "", `/?demo=1&state=seed-setup&view=mission${type}`);
      render(<App />);
      fireEvent.click((await screen.findAllByRole("button", { name: /^Upload (a|the) / }))[0]!);
      const options = vi.mocked(openDialog).mock.calls[0][0] as {
        filters: { extensions: string[] }[];
      };
      return options.filters[0].extensions;
    } finally {
      delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    }
  }
  // scenario: The pack picker offers every starter pack kind
  it("offers a module, a zip, or one audio file (D-117)", async () => {
    const extensions = await chosenExtensions();
    for (const kind of ["zip", "mod", "it", "wav", "flac", "mp3", "ogg"]) {
      expect(extensions).toContain(kind);
    }
    expect(extensions).not.toContain("7z");
    expect(extensions).not.toContain("rar");
  });
});

describe("a finished pack upload", () => {
  it("reloads the mission so the join message includes the pack", async () => {
    vi.mocked(loadMissionControl).mockClear();
    vi.mocked(uploadPack).mockResolvedValue({
      id: "pack-1",
      filename: "starter.zip",
      sha256: "00".repeat(32),
      size: 1024,
      locked: false,
    });
    vi.mocked(openDialog).mockResolvedValue("/tmp/starter.zip");
    window.history.pushState({}, "", "/?demo=1&state=seed-setup&view=mission");
    render(<App />);
    const upload = (await screen.findAllByRole("button", { name: /^Upload (a|the) / }))[0]!;
    const before = vi.mocked(loadMissionControl).mock.calls.length;
    fireEvent.click(upload);
    await waitFor(() => expect(uploadPack).toHaveBeenCalledWith(expect.any(String)));
    await waitFor(() =>
      expect(vi.mocked(loadMissionControl).mock.calls.length).toBeGreaterThan(before),
    );
  });
});
