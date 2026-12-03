import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { AuditLogView } from "./views/AuditLog";
import type { AuditEntry } from "./types";
import { TrackNamesContext } from "./trackNames";

const entries: AuditEntry[] = [
  {
    id: "audit-2",
    at: "16 Nov, 21:00",
    atSeconds: 1_794_855_600,
    actor: "Host",
    action: "Deadline extended",
    subject: "SP6SB8 · Hana (R3)",
    reason: "The host gave Hana six more hours because the file was still rendering.",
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
  {
    id: "audit-0",
    at: "16 Nov, 18:00",
    atSeconds: 1_794_844_800,
    actor: "Host",
    action: "Seed round closed",
    subject: "R01",
    reason: "The host closed joining.",
    changes: [],
    details: [],
    code: "A-0000",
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
    expect(exportButton).toHaveAccessibleDescription("No entries are recorded yet.");
  });

  // TODO(scenario): map "The empty audit log states its fact once" after approval.
  it("prints no subtitle when the centred empty state carries the fact", () => {
    render(
      <AuditLogView
        entries={[]}
        hasEvent={false}
        timezone="Europe/Stockholm"
        onExport={vi.fn()}
        onNavigate={vi.fn()}
      />,
    );
    expect(screen.getByText("No event yet")).toBeInTheDocument();
    // One visible statement: the header must not repeat it.
    expect(screen.getByText("Audit log").parentElement).toBeTruthy();
    expect(document.querySelector(".page-header__description")?.textContent).toBe("");
  });

  // scenario: An audit entry without a reason shows no Reason label
  it("shows no Reason label on an entry without a reason", () => {
    render(
      <AuditLogView
        entries={[
          {
            id: "audit-9",
            at: "17 Nov, 08:00",
            atSeconds: 1_794_902_400,
            actor: "Bot",
            action: "Offer sent",
            subject: "",
            reason: "",
            changes: [],
            details: [],
            code: "A-0009",
          },
        ]}
        hasEvent
        timezone="Europe/Stockholm"
        onExport={vi.fn()}
        onNavigate={vi.fn()}
      />,
    );
    const row = document.querySelector("tr.audit-row") as HTMLElement;
    expect(within(row).queryByText("Reason")).toBeNull();
    expect(within(row).getByText("Offer sent")).toBeInTheDocument();
    expect(within(row).getByText("17 Nov, 08:00")).toBeInTheDocument();
  });

  it("shows the subject and the reason as text", () => {
    renderView();
    expect(screen.getByText("SP6SB8 · Hana (Round 3)")).toBeInTheDocument();
    expect(
      screen.getByText("The host gave Hana six more hours because the file was still rendering."),
    ).toBeInTheDocument();
  });

  it("counts the filter against the true total, not the loaded page", () => {
    // MSW-285: 3 entries are loaded of 5000, so no header may call 3 the total.
    render(
      <AuditLogView
        entries={entries}
        total={5000}
        hasEvent
        timezone="Europe/Stockholm"
        onExport={vi.fn()}
        onNavigate={vi.fn()}
      />,
    );
    const count = document.querySelector(".filter-count");
    expect(count).toHaveTextContent("3 of 5000 entries · loaded 3");
  });

  it("writes every round as prose and never as a code", () => {
    renderView();
    expect(screen.queryByText(/\(R\d+\)/)).toBeNull();
    expect(screen.getByText("SP6SB8 · Hana (Round 3)")).toBeInTheDocument();
    expect(screen.getByText("Round 1")).toBeInTheDocument();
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
  // scenario: An audit row opens with the full reason and the change

  it("opens a row with the full reason and the before and after values", () => {
    renderView();
    fireEvent.click(screen.getByText("SP6SB8 · Hana (Round 3)"));
    const dialog = screen.getByRole("dialog", {
      name: "Deadline extended · A-0042",
    });
    expect(
      within(dialog).getByText(
        "The host gave Hana six more hours because the file was still rendering.",
      ),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("Before and after")).toBeInTheDocument();
    expect(within(dialog).getAllByText("16 Nov, 21:00").length).toBeGreaterThan(0);
    expect(within(dialog).getAllByText("17 Nov, 03:00").length).toBeGreaterThan(0);
    expect(within(dialog).getByText("Extra hours")).toBeInTheDocument();
  });

  it("adds no per-row Open label", () => {
    renderView();
    // The row itself opens, so no cell or column repeats the verb.
    expect(screen.queryByRole("button", { name: /Open|Show entry/ })).toBeNull();
    expect(screen.queryByRole("columnheader", { name: /Details|Open/ })).toBeNull();
  });

  it("opens and closes with the keyboard and puts focus back", () => {
    renderView();
    const row = screen.getByText("SP6SB8 · Hana (Round 3)").closest("tr")!;
    expect(row).toHaveAttribute("tabindex", "0");
    row.focus();
    expect(row).toHaveFocus();
    fireEvent.keyDown(row, { key: "Enter" });
    expect(screen.getByRole("dialog", { name: "Deadline extended · A-0042" })).toBeInTheDocument();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(row).toHaveFocus();
  });

  it("opens a row with the space key too", () => {
    renderView();
    const row = screen.getByText("Night Shift Vol. 2").closest("tr")!;
    row.focus();
    fireEvent.keyDown(row, { key: " " });
    expect(screen.getByRole("dialog", { name: "Event created · A-0001" })).toBeInTheDocument();
  });
});

describe("audit log keyboard", () => {
  // MSW-300: the list is one tab stop; the arrows move between rows.
  it("keeps one tab stop and moves between rows with the arrow keys", () => {
    render(
      <AuditLogView
        entries={entries}
        hasEvent
        timezone="Europe/Stockholm"
        onExport={vi.fn()}
        onNavigate={vi.fn()}
      />,
    );
    const rows = screen.getAllByRole("row").filter((row) => row.classList.contains("audit-row"));
    expect(rows.length).toBeGreaterThan(2);
    expect(rows.filter((row) => row.getAttribute("tabindex") === "0")).toHaveLength(1);
    rows[0]!.focus();
    fireEvent.keyDown(rows[0]!, { key: "ArrowDown" });
    expect(document.activeElement).toBe(rows[1]);
    fireEvent.keyDown(rows[1]!, { key: "ArrowUp" });
    expect(document.activeElement).toBe(rows[0]);
  });
});

describe("AuditLogView with Hide names on (R2 M3)", () => {
  const masked: AuditEntry[] = [
    {
      id: "audit-9",
      at: "16 Nov, 21:00",
      atSeconds: 1_794_855_600,
      actor: "Kwame",
      action: "Deadline extended",
      subject: "Mira's seed · Kwame (Round 3)",
      reason: "Kwame asked for six more hours.",
      changes: [{ label: "Holder", before: "Hana", after: "Kwame" }],
      details: [
        { label: "Participant", value: "Kwame" },
        { label: "Track code", value: "S7F3A" },
      ],
      code: "A-0042",
      people: ["Hana", "Kwame", "Mira"],
    },
  ];

  function renderMasked(hidden: boolean) {
    render(
      <TrackNamesContext.Provider value={{ owners: { S7F3A: "Mira" }, hidden }}>
        <AuditLogView
          entries={masked}
          hasEvent
          timezone="Europe/Stockholm"
          onExport={vi.fn()}
          onNavigate={vi.fn()}
        />
      </TrackNamesContext.Provider>,
    );
  }

  // scenario: Hide names hides every name in the audit log
  it("hides every person name and the seed owner when names are hidden", () => {
    renderMasked(true);
    const table = screen.getByRole("table");
    expect(table).toHaveTextContent("A track · a person (Round 3)");
    expect(table).not.toHaveTextContent(/Mira|Kwame|Hana/);
    fireEvent.click(screen.getByText("A track · a person (Round 3)"));
    const dialog = screen.getByRole("dialog");
    expect(dialog).not.toHaveTextContent(/Mira|Kwame|Hana/);
    // The code is internal: with names hidden it stays out of view too.
    expect(dialog).not.toHaveTextContent("S7F3A");
  });

  it("shows the names when names are visible", () => {
    renderMasked(false);
    expect(screen.getByRole("table")).toHaveTextContent("Mira's seed · Kwame (Round 3)");
  });
});

// D-123: one audit filter covers Stepped in and Step in undone.
describe("the Step in audit filter", () => {
  it("groups both Step in actions under one option", () => {
    const step = (id: string, action: string): AuditEntry => ({
      ...entries[1]!,
      id,
      action,
      subject: "Mira",
      reason: "The person pressed Step in.",
    });
    render(
      <AuditLogView
        entries={[step("audit-9", "Stepped in"), step("audit-8", "Step in undone"), ...entries]}
        hasEvent
        timezone="Europe/Stockholm"
        onExport={vi.fn()}
        onNavigate={vi.fn()}
      />,
    );
    const filter = screen.getByLabelText("Filter by action");
    const options = within(filter)
      .getAllByRole("option")
      .map((option) => option.textContent);
    expect(options).toContain("Step in");
    expect(options).not.toContain("Stepped in");
    fireEvent.change(filter, { target: { value: "Step in" } });
    expect(screen.getByRole("status")).toHaveTextContent(/^2 of/);
  });
});
