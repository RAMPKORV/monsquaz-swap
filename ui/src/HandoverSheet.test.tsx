import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { HandoverSheetDialog } from "./HandoverSheet";
import type { HandoverSheet } from "./types";

const sheet: HandoverSheet = {
  header: {
    eventName: "Winter Swap",
    mode: "Classic",
    scheduleVersion: 3,
    exportedAt: 1_700_000_000,
    rounds: 3,
    tracks: 2,
    plannedCells: 3,
    gaps: 1,
    fillIns: 1,
    rows: 5,
  },
  rows: [],
};

describe("the handover sheet dialog", () => {
  // scenario: The host saves the sheet with a committed schedule
  it("shows the event counts and saves each format", async () => {
    const onLoad = vi.fn().mockResolvedValue(sheet);
    const onExport = vi.fn().mockResolvedValue(true);
    const onClose = vi.fn();
    render(<HandoverSheetDialog open onClose={onClose} onLoad={onLoad} onExport={onExport} />);

    expect(await screen.findByText("Winter Swap")).toBeInTheDocument();
    expect(screen.getByText("v3")).toBeInTheDocument();
    expect(screen.getByText("5")).toBeInTheDocument();
    expect(onLoad).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Save CSV" }));
    await waitFor(() => expect(onExport).toHaveBeenCalledWith("csv"));
    await waitFor(() => expect(onClose).toHaveBeenCalled());

    fireEvent.click(screen.getByRole("button", { name: "Save printable page" }));
    await waitFor(() => expect(onExport).toHaveBeenCalledWith("html"));
  });

  it("keeps the dialog open and names the problem when a save fails", async () => {
    const onLoad = vi.fn().mockResolvedValue(sheet);
    const onExport = vi.fn().mockRejectedValue(new Error("Disk is full"));
    const onClose = vi.fn();
    render(<HandoverSheetDialog open onClose={onClose} onLoad={onLoad} onExport={onExport} />);

    await screen.findByText("Winter Swap");
    fireEvent.click(screen.getByRole("button", { name: "Save CSV" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Disk is full");
    expect(onClose).not.toHaveBeenCalled();
  });

  it("stops the reading line and offers a retry after a failed load", async () => {
    const onLoad = vi
      .fn()
      .mockRejectedValueOnce(new Error("The file could not be read"))
      .mockResolvedValueOnce(sheet);
    render(<HandoverSheetDialog open onClose={vi.fn()} onLoad={onLoad} onExport={vi.fn()} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("The file could not be read");
    expect(screen.queryByText("Reading the schedule…")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText("Winter Swap")).toBeInTheDocument();
    expect(onLoad).toHaveBeenCalledTimes(2);
  });

  // D-123: a late file counts; the sheet counts the late cells.
  it("counts the late files", async () => {
    const late = { ...sheet, lateCells: [{ round: 3, trackCode: "SAAAA" }] };
    render(
      <HandoverSheetDialog
        open
        onClose={vi.fn()}
        onLoad={vi.fn().mockResolvedValue(late)}
        onExport={vi.fn()}
      />,
    );
    const term = await screen.findByText("Late files");
    expect(term.nextElementSibling).toHaveTextContent("1");
  });
});
