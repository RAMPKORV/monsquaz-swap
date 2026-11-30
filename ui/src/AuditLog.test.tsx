import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { AuditLogView } from "./views/AuditLog";
import type { AuditEntry } from "./types";

const entries: AuditEntry[] = [
  {
    id: "audit-2",
    at: "16 Nov, 21:00",
    atSeconds: 1_794_855_600,
    actor: "Host",
    action: "Deadline extended",
    subject: "SP6SB8 · Hana (R3)",
    reason:
      "The host gave Hana six more hours because the file was still rendering.",
    changes: [{ label: "Due date", before: "16 Nov, 21:00", after: "17 Nov, 03:00" }],
    details: [{ label: "Extra hours", value: "6" }],
    code: "A-0042",
  },
  {
    id: "audit-1",
    at: "16 Nov, 19:00",
    atSeconds: 1_794_848_400,
    actor: "Host",
    action: "Event created",
    subject: "Night Shift Vol. 2",
    reason: "The host created the event.",
    changes: [],
    details: [],
    code: "A-0001",
  },
];

function renderView() {
  render(
    <AuditLogView
      entries={entries}
      hasEvent
      timezone="Europe/Stockholm"
      onExport={vi.fn()}
      onNavigate={vi.fn()}
    />,
  );
}

describe("AuditLogView", () => {
  it("disables Export CSV on a log with no event and says why", () => {
    render(
      <AuditLogView
        entries={[]}
        hasEvent={false}
        timezone="Europe/Stockholm"
        onExport={vi.fn()}
        onNavigate={vi.fn()}
      />,
    );
    const exportButton = screen.getByRole("button", { name: "Export CSV" });
    expect(exportButton).toBeDisabled();
    const reason = screen.getByText("There is no event yet. Nothing is recorded.");
    expect(exportButton).toHaveAttribute("aria-describedby", reason.id);
    expect(screen.queryByText(/Event timezone/i)).not.toBeInTheDocument();
  });

  it("disables Export CSV on an empty log for an event and says why", () => {
    render(
      <AuditLogView
        entries={[]}
        hasEvent
        timezone="Europe/Stockholm"
        onExport={vi.fn()}
        onNavigate={vi.fn()}
      />,
    );
    const exportButton = screen.getByRole("button", { name: "Export CSV" });
    expect(exportButton).toBeDisabled();
    expect(exportButton).toHaveAccessibleDescription(
      "No entries are recorded yet.",
    );
  });

  it("shows the subject and the reason as text", () => {
    renderView();
    expect(screen.getByText("SP6SB8 · Hana (R3)")).toBeInTheDocument();
    expect(
      screen.getByText(
        "The host gave Hana six more hours because the file was still rendering.",
      ),
    ).toBeInTheDocument();
  });

  it("keeps every value out of a tooltip", () => {
    const { container } = render(
      <AuditLogView
        entries={entries}
        hasEvent
        timezone="Europe/Stockholm"
        onExport={vi.fn()}
        onNavigate={vi.fn()}
      />,
    );
    expect(container.querySelector("[title]")).toBeNull();
  });

  it("opens a row with the full reason and the before and after values", () => {
    renderView();
    fireEvent.click(
      screen.getByRole("button", { name: /A-0042/ }),
    );
    const dialog = screen.getByRole("dialog", {
      name: "Deadline extended · A-0042",
    });
    expect(
      within(dialog).getByText(
        "The host gave Hana six more hours because the file was still rendering.",
      ),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("Before and after")).toBeInTheDocument();
    expect(
      within(dialog).getAllByText("16 Nov, 21:00").length,
    ).toBeGreaterThan(0);
    expect(
      within(dialog).getAllByText("17 Nov, 03:00").length,
    ).toBeGreaterThan(0);
    expect(within(dialog).getByText("Extra hours")).toBeInTheDocument();
  });

  it("opens a row with the mouse too", () => {
    renderView();
    fireEvent.click(screen.getByText("SP6SB8 · Hana (R3)"));
    expect(
      screen.getByRole("dialog", { name: "Deadline extended · A-0042" }),
    ).toBeInTheDocument();
  });

  it("opens and closes with the keyboard and puts focus back", () => {
    renderView();
    const open = screen.getByRole("button", { name: /A-0001/ });
    open.focus();
    expect(open).toHaveFocus();
    fireEvent.click(open);
    expect(
      screen.getByRole("dialog", { name: "Event created · A-0001" }),
    ).toBeInTheDocument();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(open).toHaveFocus();
  });
});
