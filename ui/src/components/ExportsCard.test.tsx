import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { ExportsCard } from "./ExportsCard";
import {
  exportKeepsakes,
  exportRevealZip,
  exportRunbook,
  loadExportReadiness,
} from "../data/client";
import { save } from "@tauri-apps/plugin-dialog";

vi.mock("../data/client", () => ({
  isDemoMode: () => false,
  describeHostError: (error: unknown) => ({
    message: error instanceof Error ? error.message : String(error),
  }),
  loadExportReadiness: vi.fn(),
  exportRevealZip: vi.fn(),
  exportRunbook: vi.fn(),
  exportKeepsakes: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  save: vi.fn(),
}));

beforeEach(() => {
  vi.mocked(save).mockReset();
  vi.mocked(exportRevealZip).mockReset();
  vi.mocked(exportRunbook).mockReset();
  vi.mocked(exportKeepsakes).mockReset();
  vi.mocked(loadExportReadiness).mockResolvedValue({
    revealZip: null,
    runbook: null,
    keepsakes: "The final audio is missing for SUENNZ.",
  });
});

// TODO(scenario): map "The host downloads the runbook", "The host downloads
// the keepsakes", and "A download that cannot run names its reason" after
// approval.
// MSW-125/126: the two document exports sit next to the reveal ZIP, and a
// button that cannot run names its reason.
describe("album exports", () => {
  it("offers all three downloads and states the keepsake blocker", async () => {
    render(<ExportsCard />);
    await waitFor(() =>
      expect(
        screen.getByRole("button", { name: "Download keepsakes" }),
      ).toBeDisabled(),
    );
    expect(
      screen.getByText("The final audio is missing for SUENNZ."),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Download runbook" }),
    ).toBeEnabled();
    expect(
      screen.getByRole("button", { name: "Download reveal ZIP" }),
    ).toBeEnabled();
  });

  it("runs the runbook command with the path the host chose", async () => {
    vi.mocked(save).mockResolvedValue("/home/host/monsquaz-runbook.zip");
    vi.mocked(exportRunbook).mockResolvedValue(undefined);
    render(<ExportsCard />);
    const button = await screen.findByRole("button", {
      name: "Download runbook",
    });
    await waitFor(() => expect(button).toBeEnabled());
    fireEvent.click(button);
    await waitFor(() =>
      expect(exportRunbook).toHaveBeenCalledWith(
        "/home/host/monsquaz-runbook.zip",
      ),
    );
    expect(
      await screen.findByText("Runbook saved as monsquaz-runbook.zip."),
    ).toBeInTheDocument();
  });

  it("runs the keepsake command and shows the host-only folder map", async () => {
    vi.mocked(loadExportReadiness).mockResolvedValue({
      revealZip: null,
      runbook: null,
      keepsakes: null,
    });
    vi.mocked(save).mockResolvedValue("/home/host/monsquaz-keepsakes.zip");
    vi.mocked(exportKeepsakes).mockResolvedValue([
      {
        folder: "track-01",
        userId: "100",
        displayName: "Noor",
        tracks: ["SUENNZ"],
      },
    ]);
    render(<ExportsCard />);
    const button = await screen.findByRole("button", {
      name: "Download keepsakes",
    });
    await waitFor(() => expect(button).toBeEnabled());
    fireEvent.click(button);
    await waitFor(() =>
      expect(exportKeepsakes).toHaveBeenCalledWith(
        "/home/host/monsquaz-keepsakes.zip",
      ),
    );
    expect(await screen.findByText(/track-01/)).toBeInTheDocument();
    expect(screen.getByText(/Noor/)).toBeInTheDocument();
  });

  it("keeps the ZIP download wired to its command", async () => {
    vi.mocked(save).mockResolvedValue("/home/host/monsquaz-reveal.zip");
    vi.mocked(exportRevealZip).mockResolvedValue(
      "/home/host/monsquaz-reveal.zip",
    );
    render(<ExportsCard />);
    const button = await screen.findByRole("button", {
      name: "Download reveal ZIP",
    });
    await waitFor(() => expect(button).toBeEnabled());
    fireEvent.click(button);
    await waitFor(() =>
      expect(exportRevealZip).toHaveBeenCalledWith(
        "/home/host/monsquaz-reveal.zip",
      ),
    );
  });
});
