import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { save } from "@tauri-apps/plugin-dialog";
import { HostFilesCard } from "./HostFiles";
import { exportRunbook, loadExportReadiness } from "../../data/client";

vi.mock("../../data/client", () => ({
  isDemoMode: () => false,
  describeHostError: (error: unknown) => ({
    message: error instanceof Error ? error.message : String(error),
  }),
  loadExportReadiness: vi.fn(),
  exportRunbook: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn() }));

beforeEach(() => {
  vi.mocked(save).mockReset();
  vi.mocked(exportRunbook).mockReset();
  vi.mocked(loadExportReadiness).mockResolvedValue({
    revealZip: null,
    runbook: null,
    keepsakes: null,
  });
});

// D-123: the runbook sits beside the handover sheet, each with its one-line purpose.
describe("host files on Mission control", () => {
  // scenario: The runbook sits beside the handover sheet
  it("shows both host files with their purpose and saves the runbook", async () => {
    const openHandover = vi.fn();
    vi.mocked(save).mockResolvedValue("/home/host/monsquaz-runbook.zip");
    vi.mocked(exportRunbook).mockResolvedValue(undefined);
    render(<HostFilesCard onOpenHandover={openHandover} />);
    const handover = screen.getByRole("button", { name: "Handover sheet" });
    expect(handover).toHaveAccessibleDescription(/co-host or a second computer takes over/);
    fireEvent.click(handover);
    expect(openHandover).toHaveBeenCalled();
    const runbook = screen.getByRole("button", { name: "Download runbook" });
    await waitFor(() => expect(runbook).toBeEnabled());
    expect(runbook).toHaveAccessibleDescription(/plan or run the event offline/);
    fireEvent.click(runbook);
    await waitFor(() =>
      expect(exportRunbook).toHaveBeenCalledWith("/home/host/monsquaz-runbook.zip"),
    );
    expect(await screen.findByText("Runbook saved as monsquaz-runbook.zip.")).toBeInTheDocument();
  });

  it("names the reason while the runbook cannot run", async () => {
    vi.mocked(loadExportReadiness).mockResolvedValue({
      revealZip: null,
      runbook: "The schedule is not generated yet.",
      keepsakes: null,
    });
    render(<HostFilesCard onOpenHandover={() => undefined} />);
    expect(await screen.findByText("The schedule is not generated yet.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Download runbook" })).toBeDisabled();
    // A real blocker has no Retry: only a failed load does.
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  });

  // D-124 (R5 M3): the queue host can download the runbook, and a failed
  // readiness load can be retried.
  it("retries a failed readiness load and then lets the host download", async () => {
    vi.mocked(loadExportReadiness)
      .mockRejectedValueOnce(new Error("The app did not answer."))
      .mockResolvedValueOnce({ revealZip: null, runbook: null, keepsakes: null });
    render(<HostFilesCard onOpenHandover={() => undefined} />);
    expect(await screen.findByText("The app did not answer.")).toBeInTheDocument();
    const runbook = screen.getByRole("button", { name: "Download runbook" });
    expect(runbook).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(runbook).toBeEnabled());
    expect(loadExportReadiness).toHaveBeenCalledTimes(2);
  });
});
